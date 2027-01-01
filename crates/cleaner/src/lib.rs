//! The only part of the app that removes files. When unsure, it refuses.
//! See docs/design-spec.md section 4.

mod cleaner;
mod guard;
mod paths;
mod progress;
mod remover;
mod system;
mod tree;

pub use cleaner::{Approval, Cleaner, Parts, SafeJob};
pub use guard::{Checked, Guard, GuardConfig};
pub use remover::WindowsRemover;
pub use system::WindowsSystem;

/// Threads for one run. Four deletes small files fastest; more gets slower again.
fn workers() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get()).min(4)
}

#[cfg(test)]
mod tests;
