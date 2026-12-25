//! `QuickJS` on a thread of its own.
//!
//! Everything that code can wait for (the host, a timer) goes through one gate. Closing it
//! makes all of it fail at once, so the code of a stopped call runs out by itself and
//! nothing of it acts later.

use crate::{
    files, inspect,
    output::{Collector, media_type},
    rewrite::redeclarable,
    session::{Host, Reply},
    url,
};
use rquickjs::{
    AsyncContext, AsyncRuntime, CatchResultExt as _, CaughtError, Ctx, Exception, Function, IntoJs, Object, Promise, TypedArray, Value,
    context::EvalOptions,
    loader::{BuiltinLoader, BuiltinResolver},
    prelude::{Async, Func},
};
use std::{
    cell::RefCell,
    pin::pin,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::{JoinHandle, LocalSet},
};
use tokio_util::task::AbortOnDropHandle;

const PRELUDE: [&str; 2] = [include_str!("prelude.js"), include_str!("url.js")];
const MAX_MEMORY: usize = 1024 * 1024 * 1024;
const MAX_STACK: usize = 8 * 1024 * 1024;
/// How long the code of a stopped call may still run before the session is started anew.
const RUN_OUT: Duration = Duration::from_secs(2);
const STOPPED: &str = "This js call was stopped (timeout or cancel); its remaining steps did not run.";

/// The modules that `import()` finds, with their named exports.
const MODULES: &[(&str, &str)] = &[
    (
        "fs",
        "readFileSync, writeFileSync, appendFileSync, mkdirSync, readdirSync, statSync, unlinkSync, rmSync, copyFileSync, renameSync, existsSync, promises",
    ),
    ("fs/promises", "readFile, writeFile, appendFile, mkdir, readdir, stat, unlink, rm, copyFile, rename, access"),
    ("path", "sep, normalize, basename, join, resolve, dirname, extname, isAbsolute"),
    ("os", "homedir, tmpdir, EOL"),
];

/// What the engine works with.
pub(crate) struct World {
    pub host: Arc<dyn Host>,
    /// Where the host's work runs, so that busy code does not hold it up.
    pub runtime: tokio::runtime::Handle,
    pub gate: watch::Sender<bool>,
    pub interrupt: Arc<AtomicBool>,
}

pub(crate) enum Command {
    Run { code: String, done: oneshot::Sender<Ended> },
    Reset { done: oneshot::Sender<Result<(), String>> },
}

/// How a call ended.
#[derive(Debug)]
pub(crate) struct Ended {
    pub collector: Collector,
    pub result: Result<Option<String>, String>,
    /// The code did not run out, and the bindings are gone.
    pub is_reset: bool,
}

/// The output of the running call. Between calls there is none.
type Running = Rc<RefCell<Option<Collector>>>;
/// Errors in promises that nobody waits for.
type Unhandled = Rc<RefCell<Vec<String>>>;

/// Serve a session until its owner is gone.
pub(crate) fn run(world: World, mut commands: mpsc::UnboundedReceiver<Command>, started: oneshot::Sender<Result<(), String>>) {
    let runtime = match tokio::runtime::Builder::new_current_thread().enable_time().build() {
        Ok(runtime) => runtime,
        Err(error) => return drop(started.send(Err(error.to_string()))),
    };
    LocalSet::new().block_on(&runtime, async move {
        let mut engine = match JavaScript::start(&world).await {
            Ok(engine) => engine,
            Err(error) => return drop(started.send(Err(error))),
        };
        // Nobody waits any more when an answer cannot be sent.
        let _ = started.send(Ok(()));
        while let Some(command) = commands.recv().await {
            match command {
                Command::Run { code, done } => {
                    let ended = engine.call(&code, &world).await;
                    if ended.is_reset {
                        drop(engine);
                        engine = match JavaScript::start(&world).await {
                            Ok(fresh) => fresh,
                            Err(error) => return drop(done.send(Ended { result: Err(error), ..ended })),
                        };
                    }
                    let _ = done.send(ended);
                }
                Command::Reset { done } => {
                    drop(engine);
                    engine = match JavaScript::start(&world).await {
                        Ok(fresh) => fresh,
                        Err(error) => return drop(done.send(Err(error))),
                    };
                    let _ = done.send(Ok(()));
                }
            }
        }
    });
}

struct JavaScript {
    context: AsyncContext,
    runtime: AsyncRuntime,
    running: Running,
    unhandled: Unhandled,
    /// Goes on with what the code left running between calls.
    driver: JoinHandle<()>,
}

impl Drop for JavaScript {
    fn drop(&mut self) {
        self.driver.abort();
    }
}

impl JavaScript {
    /// The engine before it has to be gone: only the interrupt stops code that it left running.
    async fn start(world: &World) -> Result<Self, String> {
        world.interrupt.store(false, Ordering::Relaxed);
        let error = |error: rquickjs::Error| error.to_string();
        let runtime = AsyncRuntime::new().map_err(error)?;
        runtime.set_memory_limit(MAX_MEMORY).await;
        runtime.set_max_stack_size(MAX_STACK).await;
        let interrupt = world.interrupt.clone();
        runtime.set_interrupt_handler(Some(Box::new(move || interrupt.load(Ordering::Relaxed)))).await;

        let unhandled = Unhandled::default();
        let rejections = unhandled.clone();
        let track = move |_: Ctx<'_>, _: Value<'_>, reason: Value<'_>, is_handled: bool| {
            let message = inspect::error_text(&reason);
            let mut rejections = rejections.borrow_mut();
            if !is_handled {
                rejections.push(message);
            } else if let Some(at) = rejections.iter().position(|known| *known == message) {
                rejections.remove(at);
            }
        };
        runtime.set_host_promise_rejection_tracker(Some(Box::new(track))).await;

        let (mut resolver, mut loader) = (BuiltinResolver::default(), BuiltinLoader::default());
        for (name, exports) in MODULES {
            for name in [(*name).to_owned(), format!("node:{name}")] {
                loader.add_module(
                    &*name,
                    format!("const module = require({name:?});\nexport default module;\nexport const {{ {exports} }} = module;"),
                );
                resolver.add_module(name);
            }
        }
        runtime.set_loader(resolver, loader).await;

        let context = AsyncContext::full(&runtime).await.map_err(error)?;
        let running = Running::default();
        let globals = world.host.globals();
        context
            .with(|ctx| {
                let define = || {
                    let host = host_object(&ctx, world, &running)?;
                    PRELUDE.into_iter().chain([globals]).try_for_each(|part| ctx.eval::<Function, _>(part)?.call::<_, ()>((host.clone(),)))
                };
                define().catch(&ctx).map_err(|error| error.to_string())
            })
            .await?;
        let rest = runtime.drive();
        let driver = tokio::task::spawn_local(async move {
            let mut rest = pin!(rest);
            // It ends with every job that fails, and goes on when it is asked again.
            while rest.as_mut().await.is_err() {
                tokio::task::yield_now().await;
            }
        });
        Ok(Self { context, runtime, running, unhandled, driver })
    }

    async fn call(&self, code: &str, world: &World) -> Ended {
        self.running.replace(Some(Collector::default()));
        self.unhandled.borrow_mut().clear();
        let mut gate = world.gate.subscribe();
        let result = tokio::select! {
            biased;
            _ = gate.wait_for(|is_closed| *is_closed) => Err(STOPPED.to_owned()),
            result = self.evaluate(code) => result,
        };
        let is_stopped = *gate.borrow();
        // With the gate closed nothing can be waited for, so the code comes to its end.
        let ran_out = !is_stopped || tokio::time::timeout(RUN_OUT, self.run_out()).await.is_ok();
        let result = result.and_then(|value| match self.unhandled.borrow().first() {
            Some(error) => Err(format!("{error} (in a promise that was not awaited)")),
            None => Ok(value),
        });
        Ended { collector: self.running.take().unwrap_or_default(), result, is_reset: !ran_out }
    }

    /// Run everything that is left. Jobs that fail are of no interest any more.
    async fn run_out(&self) {
        while self.runtime.idle().await.is_err() {
            // Jobs that keep adding jobs would otherwise never let the time limit pass.
            tokio::task::yield_now().await;
        }
    }

    /// Run code and return its last value as text.
    async fn evaluate(&self, code: &str) -> Result<Option<String>, String> {
        let code = redeclarable(code).into_owned();
        let evaluated = self.context.async_with(async |ctx| {
            let mut options = EvalOptions::default();
            (options.strict, options.promise) = (false, true);
            let value = async {
                let done: Object = ctx.eval_with_options::<Promise, _>(code, options)?.into_future().await?;
                let value: Value = done.get("value")?;
                // Forgetting the `await` of the last call is common, and its result is what counts.
                match value.as_promise() {
                    Some(promise) => promise.clone().into_future().await,
                    None => Ok(value),
                }
            };
            match value.await.catch(&ctx) {
                Ok(value) if value.is_undefined() => Ok(None),
                Ok(value) => Ok(Some(inspect::inspect(value))),
                Err(CaughtError::Exception(exception)) => Err(inspect::error_text(exception.as_value())),
                Err(CaughtError::Value(value)) => Err(inspect::error_text(&value)),
                Err(CaughtError::Error(error)) => Err(format!("Error: {error}")),
            }
        });
        evaluated.await.unwrap_or_else(|error| Err(format!("Error: {error}")))
    }
}

/// The result of a function that the code waits for.
enum Answer {
    Nothing,
    Reply(Reply),
    Failed(String),
}

impl<'js> IntoJs<'js> for Answer {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        match self {
            Self::Nothing => Ok(Value::new_undefined(ctx.clone())),
            Self::Reply(Reply::Json(value)) => ctx.json_parse(value.to_string()),
            Self::Reply(Reply::Bytes(bytes)) => TypedArray::new(ctx.clone(), bytes).map(TypedArray::into_value),
            Self::Failed(message) => Err(Exception::throw_message(ctx, &message)),
        }
    }
}

/// Wait for something, or until the gate closes.
async fn through(mut gate: watch::Receiver<bool>, work: impl Future<Output = Answer>) -> Answer {
    tokio::select! {
        biased;
        _ = gate.wait_for(|is_closed| *is_closed) => Answer::Failed(STOPPED.to_owned()),
        answer = work => answer,
    }
}

/// What the prelude and the host's own JavaScript build on.
fn host_object<'js>(ctx: &Ctx<'js>, world: &World, running: &Running) -> rquickjs::Result<Object<'js>> {
    const NOT_RUNNING: &str = "Output is only available while js is executing.";
    let object = Object::new(ctx.clone())?;
    let (host, runtime, gate) = (world.host.clone(), world.runtime.clone(), world.gate.clone());
    let call = move |request: String| {
        let (host, runtime, gate) = (host.clone(), runtime.clone(), gate.subscribe());
        through(gate, async move {
            let request = match serde_json::from_str(&request) {
                Ok(request) => request,
                Err(error) => return Answer::Failed(error.to_string()),
            };
            // Dropped with the call, and the work with it.
            match AbortOnDropHandle::new(runtime.spawn(host.call(request))).await {
                Ok(Ok(reply)) => Answer::Reply(reply),
                Ok(Err(message)) => Answer::Failed(message),
                Err(error) => Answer::Failed(error.to_string()),
            }
        })
    };
    object.set("request", Function::new(ctx.clone(), Async(call))?)?;
    let host = world.host.clone();
    let peek = move |request: String| {
        let request = serde_json::from_str(&request).map_err(|error| error.to_string());
        match request.and_then(|request| host.peek(request)) {
            Ok(answer) => Answer::Reply(Reply::Json(answer)),
            Err(message) => Answer::Failed(message),
        }
    };
    object.set("peek", Function::new(ctx.clone(), peek)?)?;
    let gate = world.gate.clone();
    let sleep = move |ms: f64| {
        let time = Duration::try_from_secs_f64(ms / 1000.0).unwrap_or_default();
        through(gate.subscribe(), async move {
            tokio::time::sleep(time).await;
            Answer::Nothing
        })
    };
    object.set("sleep", Function::new(ctx.clone(), Async(sleep))?)?;

    let output = running.clone();
    let write = move |text: String, is_observation: rquickjs::prelude::Opt<bool>| match output.borrow_mut().as_mut() {
        Some(output) => {
            output.write(text, is_observation.0.unwrap_or(false));
            Answer::Nothing
        }
        None => Answer::Failed(NOT_RUNNING.to_owned()),
    };
    object.set("write", Function::new(ctx.clone(), write)?)?;
    let output = running.clone();
    let image = move |data: String| match (output.borrow_mut().as_mut(), media_type(&data)) {
        (Some(output), Some(media_type)) => {
            output.image(data, media_type);
            Answer::Nothing
        }
        (None, _) => Answer::Failed(NOT_RUNNING.to_owned()),
        (_, None) => Answer::Failed("nodeRepl.emitImage takes PNG, JPEG or WebP".to_owned()),
    };
    object.set("image", Function::new(ctx.clone(), image)?)?;

    object.set("inspect", Func::from(inspect::inspect))?;
    object.set("files", files::functions(ctx)?)?;
    object.set("url", url::functions(ctx)?)?;
    let directory = std::env::current_dir().unwrap_or_default();
    object.set("directory", directory.to_string_lossy().into_owned())?;
    object.set("home", std::env::home_dir().unwrap_or_default().to_string_lossy().into_owned())?;
    object.set("temporary", std::env::temp_dir().to_string_lossy().into_owned())?;
    Ok(object)
}
