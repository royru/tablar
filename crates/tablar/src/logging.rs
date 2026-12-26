//! Logs to stderr and to `tablar.log` in the data folder, since stderr is lost when the
//! app is launched from Finder.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use log::{error, info, warn};

/// At startup, a log larger than this is moved to `tablar.log.old`.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

struct Tee(File);

impl Write for Tee {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // stderr may be closed; the file is what counts
        let _ = io::stderr().write_all(buf);
        self.0.write_all(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

fn open(data_dir: &Path) -> io::Result<File> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join("tablar.log");
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        fs::rename(&path, data_dir.join("tablar.log.old"))?;
    }
    OpenOptions::new().create(true).append(true).open(path)
}

/// Without a data folder, or if the file cannot be opened, logs go to stderr only.
pub fn init(data_dir: Option<&Path>) {
    let env = env_logger::Env::default().default_filter_or("info");
    let mut builder = env_logger::Builder::from_env(env);
    let file = data_dir.map(open).transpose();
    let failed = match file {
        Ok(Some(file)) => {
            builder.target(env_logger::Target::Pipe(Box::new(Tee(file))));
            None
        }
        Ok(None) => None,
        Err(e) => Some(e),
    };
    builder.init();
    if let Some(e) = failed {
        warn!("[main] no log file: {e}");
    }
    info!("[main] Tablar {}", env!("CARGO_PKG_VERSION"));

    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic| {
        error!("[main] {panic}");
        default_hook(panic);
    }));
}
