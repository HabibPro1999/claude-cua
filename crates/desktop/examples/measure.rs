//! Read a window several times and print sizes and times, never its content.
//! `cargo run --release --example measure -- <pid>`

use cua_desktop::{Reader, View};
use std::time::{Duration, Instant};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let pid = std::env::args().nth(1).ok_or("usage: measure <pid>")?.parse()?;
    let reader = Reader::connect().await?;
    for _ in 0..5 {
        let started = Instant::now();
        let window = reader.read(pid, |title| !title.is_empty(), Duration::from_secs(10)).await?;
        let read = started.elapsed();
        let tree = window.tree();
        let printing = Instant::now();
        let (full, controls) = (tree.render(View::Full), tree.render(View::Controls));
        println!(
            "{} elements in {read:.0?}, printed in {:.1?}: {} characters, {} with controls only",
            tree.elements().len(),
            printing.elapsed(),
            full.chars().count(),
            controls.chars().count()
        );
    }
    Ok(())
}
