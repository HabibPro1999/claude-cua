//! The files of the user, for the parts of `node:fs` that scripts use.
//!
//! Errors carry the code that Node.js gives them, because scripts check for "ENOENT".

use rquickjs::{Ctx, Exception, Object, TypedArray, prelude::Func};
use std::{fs, io, path::Path, time::UNIX_EPOCH};

fn failed(ctx: &Ctx<'_>, error: &io::Error, action: &str, path: &str) -> rquickjs::Error {
    let code = match error.kind() {
        io::ErrorKind::NotFound => "ENOENT",
        io::ErrorKind::PermissionDenied => "EACCES",
        io::ErrorKind::AlreadyExists => "EEXIST",
        io::ErrorKind::IsADirectory => "EISDIR",
        io::ErrorKind::NotADirectory => "ENOTDIR",
        io::ErrorKind::DirectoryNotEmpty => "ENOTEMPTY",
        _ => "EIO",
    };
    match Exception::from_message(ctx.clone(), &format!("{code}: {error}, {action} '{path}'")) {
        Ok(exception) => match exception.as_object().set("code", code) {
            Ok(()) => exception.throw(),
            Err(error) => error,
        },
        Err(error) => error,
    }
}

#[expect(clippy::needless_pass_by_value, reason = "JavaScript calls them with values")]
mod calls {
    use super::{Ctx, Object, Path, TypedArray, UNIX_EPOCH, failed, fs, io};
    use base64::{Engine as _, prelude::BASE64_STANDARD};
    use rquickjs::Result;
    use std::io::Write as _;

    pub(super) fn read(ctx: Ctx<'_>, path: String) -> Result<TypedArray<'_, u8>> {
        let bytes = fs::read(&path).map_err(|error| failed(&ctx, &error, "open", &path))?;
        TypedArray::new(ctx, bytes)
    }

    pub(super) fn read_text(ctx: Ctx<'_>, path: String) -> Result<String> {
        let bytes = fs::read(&path).map_err(|error| failed(&ctx, &error, "open", &path))?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub(super) fn write_text(ctx: Ctx<'_>, path: String, text: String, append: bool) -> Result<()> {
        write(&path, text.as_bytes(), append).map_err(|error| failed(&ctx, &error, "open", &path))
    }

    /// Bytes arrive in base64: the engine gives no safe view of a buffer that code can change.
    pub(super) fn write_bytes(ctx: Ctx<'_>, path: String, base64: String, append: bool) -> Result<()> {
        let bytes = BASE64_STANDARD.decode(base64).map_err(io::Error::other);
        bytes.and_then(|bytes| write(&path, &bytes, append)).map_err(|error| failed(&ctx, &error, "open", &path))
    }

    fn write(path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
        let mut options = fs::OpenOptions::new();
        options.create(true).write(true).append(append).truncate(!append);
        options.open(path)?.write_all(bytes)
    }

    pub(super) fn exists(path: String) -> bool {
        Path::new(&path).exists()
    }

    pub(super) fn make_directory(ctx: Ctx<'_>, path: String, recursive: bool) -> Result<()> {
        let made = if recursive { fs::create_dir_all(&path) } else { fs::create_dir(&path) };
        made.map_err(|error| failed(&ctx, &error, "mkdir", &path))
    }

    pub(super) fn list(ctx: Ctx<'_>, path: String) -> Result<Vec<String>> {
        let names = || -> io::Result<Vec<String>> {
            let mut names =
                fs::read_dir(&path)?.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned())).collect::<io::Result<Vec<_>>>()?;
            names.sort();
            Ok(names)
        };
        names().map_err(|error| failed(&ctx, &error, "scandir", &path))
    }

    pub(super) fn status(ctx: Ctx<'_>, path: String) -> Result<Object<'_>> {
        let status = fs::metadata(&path).map_err(|error| failed(&ctx, &error, "stat", &path))?;
        let changed = status.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).unwrap_or_default();
        let object = Object::new(ctx)?;
        object.set("size", status.len())?;
        object.set("isDirectory", status.is_dir())?;
        object.set("mtimeMs", changed.as_secs_f64() * 1000.0)?;
        Ok(object)
    }

    pub(super) fn remove(ctx: Ctx<'_>, path: String, recursive: bool, force: bool) -> Result<()> {
        // A link is removed, and not what it points to.
        let removed = fs::symlink_metadata(&path).and_then(|status| match (status.is_dir(), recursive) {
            (true, true) => fs::remove_dir_all(&path),
            (true, false) => Err(io::ErrorKind::IsADirectory.into()),
            (false, _) => fs::remove_file(&path),
        });
        match removed {
            Err(error) if !(force && error.kind() == io::ErrorKind::NotFound) => Err(failed(&ctx, &error, "rm", &path)),
            _ => Ok(()),
        }
    }

    pub(super) fn copy(ctx: Ctx<'_>, from: String, to: String) -> Result<()> {
        fs::copy(&from, to).map(drop).map_err(|error| failed(&ctx, &error, "copyfile", &from))
    }

    pub(super) fn rename(ctx: Ctx<'_>, from: String, to: String) -> Result<()> {
        fs::rename(&from, to).map_err(|error| failed(&ctx, &error, "rename", &from))
    }
}

/// The functions that the prelude builds `node:fs` from.
pub(crate) fn functions<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Object<'js>> {
    let files = Object::new(ctx.clone())?;
    files.set("read", Func::from(calls::read))?;
    files.set("readText", Func::from(calls::read_text))?;
    files.set("writeText", Func::from(calls::write_text))?;
    files.set("writeBytes", Func::from(calls::write_bytes))?;
    files.set("exists", Func::from(calls::exists))?;
    files.set("makeDirectory", Func::from(calls::make_directory))?;
    files.set("list", Func::from(calls::list))?;
    files.set("status", Func::from(calls::status))?;
    files.set("remove", Func::from(calls::remove))?;
    files.set("copy", Func::from(calls::copy))?;
    files.set("rename", Func::from(calls::rename))?;
    Ok(files)
}
