//! The progress bar, and the hook that keeps log output from overwriting it.

use std::io::{self, Write};
use std::sync::{Mutex, MutexGuard, PoisonError};

use indicatif::ProgressBar;

/// The bar currently drawn on stderr, if any.
///
/// Dimensions are processed one at a time, so a single slot is enough.
static ACTIVE: Mutex<Option<ProgressBar>> = Mutex::new(None);

fn active() -> MutexGuard<'static, Option<ProgressBar>> {
    ACTIVE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Marks `bar` as the bar that log output has to stay above.
pub fn activate(bar: &ProgressBar) {
    *active() = Some(bar.clone());
}

/// Forgets the active bar, after it has been cleared from the screen.
pub fn deactivate() {
    *active() = None;
}

/// A writer that prints each line above the active progress bar.
///
/// The binary sends its log output through this writer, so a message logged mid-run clears the
/// bar, prints, and lets the bar redraw itself instead of leaving fragments on the terminal.
#[must_use]
pub fn log_writer() -> impl Write + Send + 'static {
    LogWriter
}

struct LogWriter;

impl Write for LogWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // Cloned out of the lock first: `suspend` takes the bar's own lock, and holding both
        // would order them the other way round from `activate`.
        let bar = active().clone();
        match bar {
            Some(bar) => bar.suspend(|| write_stderr(buf))?,
            None => write_stderr(buf)?,
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stderr().flush()
    }
}

fn write_stderr(buf: &[u8]) -> io::Result<()> {
    let mut stderr = io::stderr().lock();
    stderr.write_all(buf)?;
    stderr.flush()
}
