//! Stopping a separation on the request of the host (docs/adr/0152).
//!
//! Only the soft proof of the browser module listens: [`listen`] asks the
//! host at every [`check`] of `run`. Without a host that listens, as in the
//! CLI, a check is a read of a flag and never stops anything.
//!
//! A request is remembered until the end of `run`, so that an error dropped
//! on the way, or a loop that cannot fail, cannot turn a stopped separation
//! into a page.

use crate::error::{Error, Result};
use std::cell::Cell;

#[derive(Clone, Copy)]
enum State {
    Deaf,
    Asking(fn() -> bool),
    Stopped,
}

thread_local! {
    static STATE: Cell<State> = const { Cell::new(State::Deaf) };
}

/// Gives the state back when a scope ends, also by a panic.
struct Restore(State);

impl Drop for Restore {
    fn drop(&mut self) {
        STATE.set(self.0);
    }
}

/// The result of `run`, or an error if `ask` returned true at a check.
pub(crate) fn listen<T>(ask: fn() -> bool, run: impl FnOnce() -> Result<T>) -> Result<T> {
    let _restore = Restore(STATE.replace(State::Asking(ask)));
    let result = run();
    match STATE.get() {
        State::Stopped => Err(stopped()),
        _ => result,
    }
}

/// Runs `run` to its end without asking: for values that a document keeps,
/// so that a stop never leaves a failure in a cache.
pub(crate) fn finish<T>(run: impl FnOnce() -> T) -> T {
    let _restore = Restore(STATE.replace(State::Deaf));
    run()
}

/// Whether the host asked to stop. Asks it unless it already did.
pub(crate) fn requested() -> bool {
    match STATE.get() {
        State::Deaf => false,
        State::Stopped => true,
        State::Asking(ask) => {
            let stop = ask();
            if stop {
                STATE.set(State::Stopped);
            }
            stop
        }
    }
}

/// An error if the host asked to stop.
pub(crate) fn check() -> Result<()> {
    if requested() { Err(stopped()) } else { Ok(()) }
}

fn stopped() -> Error {
    Error::new("stopped by the host")
}

#[cfg(test)]
mod tests;
