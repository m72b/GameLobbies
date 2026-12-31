// The log file `<data dir>/logs/game-lobby.log`: rotated at `MAX_BYTES`, `MAX_FILES` kept, identical
// consecutive lines collapsed, panics recorded.
// Every line goes through `redact` before it is written, as a second line of defence behind the
// rule that secrets are never formatted into log messages.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

pub const LOG_DIR: &str = "logs";
pub const LOG_FILE: &str = "game-lobby.log";
pub const MAX_BYTES: u64 = 1_000_000;
pub const MAX_FILES: usize = 3;

pub fn log_dir(data_dir: &Path) -> PathBuf {
    data_dir.join(LOG_DIR)
}

fn file_path(dir: &Path, n: usize) -> PathBuf {
    if n == 0 {
        dir.join(LOG_FILE)
    } else {
        dir.join(format!("{LOG_FILE}.{n}"))
    }
}

struct RotatingFile {
    dir: PathBuf,
    max_bytes: u64,
    files: usize,
    file: Option<File>,
    size: u64,
}

impl RotatingFile {
    fn open(dir: &Path, max_bytes: u64, files: usize) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let mut log = Self {
            dir: dir.to_path_buf(),
            max_bytes,
            files: files.max(1),
            file: None,
            size: 0,
        };
        log.reopen()?;
        Ok(log)
    }

    fn reopen(&mut self) -> io::Result<()> {
        let path = file_path(&self.dir, 0);
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        self.size = file.metadata().map(|m| m.len()).unwrap_or(0);
        self.file = Some(file);
        Ok(())
    }

    fn rotate(&mut self) -> io::Result<()> {
        self.file = None;
        let _ = fs::remove_file(file_path(&self.dir, self.files - 1));
        for n in (0..self.files - 1).rev() {
            let from = file_path(&self.dir, n);
            if from.exists() {
                let _ = fs::rename(&from, file_path(&self.dir, n + 1));
            }
        }
        if self.files == 1 {
            let _ = fs::remove_file(file_path(&self.dir, 0));
        }
        self.reopen()
    }

    fn write_line(&mut self, line: &str) -> io::Result<()> {
        let bytes = line.len() as u64 + 1;
        if self.size > 0 && self.size + bytes > self.max_bytes {
            self.rotate()?;
        }
        if self.file.is_none() {
            self.reopen()?;
        }
        let file = self.file.as_mut().expect("log file is open");
        let mut buf = Vec::with_capacity(line.len() + 1);
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        file.write_all(&buf)?;
        self.size += bytes;
        Ok(())
    }
}

struct Sink {
    file: RotatingFile,
    last: Option<(String, String)>,
    repeats: u32,
}

impl Sink {
    fn emit(&mut self, level: log::Level, target: &str, message: &str) {
        let key = format!("{level} {target}");
        if self
            .last
            .as_ref()
            .is_some_and(|(k, m)| *k == key && m == message)
        {
            self.repeats += 1;
            return;
        }
        self.flush_repeats();
        self.write(&format!("{} {level:<5} {target} {message}", timestamp()));
        self.last = Some((key, message.to_string()));
    }

    fn flush_repeats(&mut self) {
        if self.repeats > 0 {
            let line = format!(
                "{} INFO  log (previous message repeated {} more time{})",
                timestamp(),
                self.repeats,
                if self.repeats == 1 { "" } else { "s" }
            );
            self.repeats = 0;
            self.write(&line);
        }
    }

    fn write(&mut self, line: &str) {
        let line = line.replace('\r', "").replace('\n', "\n    ");
        let line = crate::redact::redact(&line);
        let _ = self.file.write_line(&line);
        if cfg!(debug_assertions) {
            let _ = writeln!(io::stderr(), "{line}");
        }
    }
}

struct AppLogger {
    sink: Mutex<Sink>,
    max_level: log::LevelFilter,
}

impl AppLogger {
    fn sink(&self) -> MutexGuard<'_, Sink> {
        self.sink.lock().unwrap_or_else(|p| p.into_inner())
    }
}

impl log::Log for AppLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        level_allowed(metadata.target(), metadata.level(), self.max_level)
    }

    fn log(&self, record: &log::Record) {
        if self.enabled(record.metadata()) {
            self.sink()
                .emit(record.level(), record.target(), &record.args().to_string());
        }
    }

    fn flush(&self) {
        self.sink().flush_repeats();
    }
}

fn level_allowed(target: &str, level: log::Level, max: log::LevelFilter) -> bool {
    let ours = target.starts_with("game_lobby") || target == "panic";
    level
        <= if ours {
            max
        } else {
            max.min(log::LevelFilter::Warn)
        }
}

static LOGGER: OnceLock<AppLogger> = OnceLock::new();

pub fn init(data_dir: &Path) -> io::Result<()> {
    let max_level = if cfg!(debug_assertions) {
        log::LevelFilter::Debug
    } else {
        log::LevelFilter::Info
    };
    let file = RotatingFile::open(&log_dir(data_dir), MAX_BYTES, MAX_FILES)?;
    let logger = LOGGER.get_or_init(|| AppLogger {
        sink: Mutex::new(Sink {
            file,
            last: None,
            repeats: 0,
        }),
        max_level,
    });
    if log::set_logger(logger).is_ok() {
        log::set_max_level(max_level);
        install_panic_hook();
    }
    Ok(())
}

fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!(target: "panic", "{}", describe_panic(info));
        if let Some(logger) = LOGGER.get() {
            log::Log::flush(logger);
        }
        previous(info);
    }));
}

fn describe_panic(info: &std::panic::PanicHookInfo<'_>) -> String {
    let payload = info.payload();
    let message = payload
        .downcast_ref::<&str>()
        .map(|s| s.to_string())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "(non-text panic payload)".into());
    let location = info
        .location()
        .map(|l| format!("{}:{}", l.file(), l.line()))
        .unwrap_or_else(|| "unknown location".into());
    let thread = std::thread::current();
    format!(
        "panic in thread '{}' at {location}: {message}",
        thread.name().unwrap_or("unnamed")
    )
}

pub fn tail_lines(data_dir: &Path, max: usize) -> Vec<String> {
    let dir = log_dir(data_dir);
    let mut lines: Vec<String> = Vec::new();
    for n in 0..MAX_FILES {
        if lines.len() >= max {
            break;
        }
        let Ok(bytes) = fs::read(file_path(&dir, n)) else {
            continue;
        };
        let text = String::from_utf8_lossy(&bytes);
        let mut older: Vec<String> = text.lines().map(str::to_string).collect();
        older.append(&mut lines);
        lines = older;
    }
    let skip = lines.len().saturating_sub(max);
    lines.split_off(skip)
}

fn timestamp() -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    format_utc(now.as_secs(), now.subsec_millis())
}

fn format_utc(secs: u64, millis: u32) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{millis:03}Z",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

#[cfg(test)]
#[path = "applog.tests.rs"]
mod tests;
