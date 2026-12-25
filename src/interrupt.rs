//! Ctrl-C while customers are being asked. Each call to `claude` or `codex`
//! runs in its own process group, so the terminal's Ctrl-C does not reach it:
//! the run has to notice it, stop the calls, keep the answers and say how to go
//! on. At any other moment Ctrl-C ends the program at once, as usual.

use signal_hook::{consts::SIGINT, flag, low_level};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, LazyLock};

/// The exit code a shell shows for a program ended by Ctrl-C.
const EXIT_CODE: i32 = 130;

static PRESSED: LazyLock<Arc<AtomicBool>> = LazyLock::new(Arc::default);
static NOBODY_IS_ASKED: LazyLock<Arc<AtomicBool>> = LazyLock::new(|| Arc::new(true.into()));

/// Notice Ctrl-C from now on.
pub fn listen() -> std::io::Result<()> {
    let end_at_once = Arc::clone(&NOBODY_IS_ASKED);
    if cfg!(windows) {
        flag::register_conditional_shutdown(SIGINT, EXIT_CODE, end_at_once)?;
    } else {
        flag::register_conditional_default(SIGINT, end_at_once)?;
    }
    flag::register(SIGINT, Arc::clone(&PRESSED))?;
    Ok(())
}

/// Whether Ctrl-C was pressed while customers were being asked.
pub fn pressed() -> bool {
    PRESSED.load(SeqCst)
}

/// Held for as long as customers are being asked. Ctrl-C then only makes
/// [`pressed`] true, however often it is pressed, so that an impatient second
/// one cannot end the program before the calls are stopped.
pub struct Asking(());

pub fn asking() -> Asking {
    NOBODY_IS_ASKED.store(false, SeqCst);
    Asking(())
}

impl Drop for Asking {
    fn drop(&mut self) {
        NOBODY_IS_ASKED.store(true, SeqCst);
    }
}

/// End the program the way Ctrl-C ends one, so that a shell loop over several
/// run files stops too.
pub fn end_program() -> ! {
    if !cfg!(windows) {
        let _ = low_level::emulate_default_handler(SIGINT);
    }
    std::process::exit(EXIT_CODE)
}
