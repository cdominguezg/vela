use std::fs::File;
use std::path::Path;

use simplelog::{CombinedLogger, Config, ConfigBuilder, LevelFilter, SharedLogger, WriteLogger};

const LOG_FILE: &str = "vela.log";

/// Logs to stderr and to a file that is rewritten on every run. Failing to log
/// never prevents the application from starting.
pub fn init(directory: &Path) {
    let mut loggers: Vec<Box<dyn SharedLogger>> = vec![WriteLogger::new(
        LevelFilter::Info,
        config(),
        std::io::stderr(),
    )];
    let file =
        std::fs::create_dir_all(directory).and_then(|()| File::create(directory.join(LOG_FILE)));
    match file {
        Ok(file) => loggers.push(WriteLogger::new(LevelFilter::Info, config(), file)),
        Err(error) => eprintln!("Cannot create the log file: {error}"),
    }
    if let Err(error) = CombinedLogger::init(loggers) {
        eprintln!("Cannot start logging: {error}");
    }
}

/// Only Vela's own messages: HTTP libraries may log URLs that carry credentials.
fn config() -> Config {
    ConfigBuilder::new()
        .add_filter_allow_str(env!("CARGO_CRATE_NAME"))
        .build()
}
