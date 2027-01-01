//! Recipes: reviewed rules that find caches, build output, and dependency folders.
//! Built-in recipes ship in the top-level `recipes` folder. See docs/design-spec.md section 4.

mod builtin;
mod matching;
mod parse;
mod paths;

pub use builtin::built_in;
pub use matching::{find, recipe_for};
pub use parse::{load_local, parse};
pub use paths::expand;
