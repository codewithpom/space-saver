use contracts::{Recipe, RecipeOrigin};

const SOURCES: [&str; 12] = [
    include_str!("../../../recipes/npm-cache.toml"),
    include_str!("../../../recipes/uv-cache.toml"),
    include_str!("../../../recipes/pip-cache.toml"),
    include_str!("../../../recipes/user-temp.toml"),
    include_str!("../../../recipes/node-modules.toml"),
    include_str!("../../../recipes/rust-target.toml"),
    include_str!("../../../recipes/python-venv.toml"),
    include_str!("../../../recipes/gradle-cache.toml"),
    include_str!("../../../recipes/cargo-registry.toml"),
    include_str!("../../../recipes/pnpm-store.toml"),
    include_str!("../../../recipes/nuget-cache.toml"),
    include_str!("../../../recipes/npx-cache.toml"),
];

/// The recipes shipped with the app. A file that fails validation is left out;
/// the test suite checks that every shipped file loads.
pub fn built_in() -> Vec<Recipe> {
    SOURCES
        .iter()
        .filter_map(|text| super::parse(text, RecipeOrigin::BuiltIn).ok())
        .collect()
}
