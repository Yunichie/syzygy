uniffi::setup_scaffolding!();

/// Engine version, shown on the About screen and in bug reports.
#[uniffi::export]
pub fn engine_version() -> String {
    engine::VERSION.to_owned()
}
