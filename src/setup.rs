use crate::config::{
    Config,
    Severity,
};
use anyhow::{
    Context,
    ensure,
};
use camino::Utf8Path;

/// Load a config.
///
/// This prints to the stderr directly.
/// It is intended to be called BEFORE the loggers are set up.
pub(crate) fn load_config(path: &Utf8Path) -> anyhow::Result<Config> {
    eprintln!("Loading \"{path}\"...");
    let mut config =
        Config::load_from_path(path).with_context(|| format!("Failed to load \"{path}\""))?;

    eprintln!("Validating config...");
    let errors = config.validate();
    let mut error_count = 0;
    for error in errors {
        match error.severity() {
            Severity::Warn => {
                eprintln!("Validation warning: {}", error.error());
            }
            Severity::Error => {
                eprintln!("Validation error: {}", error.error());
                error_count += 1;
            }
        }
    }

    ensure!(
        error_count == 0,
        "validation failed with {error_count} errors."
    );

    Ok(config)
}
