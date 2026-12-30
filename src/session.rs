use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs::{self, File, OpenOptions},
    io,
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

fn lock(root: &Path) -> io::Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(root.join(".session.lock"))
}

pub struct Session {
    path: PathBuf,
    id: String,
    _lease: File,
}

impl Session {
    pub fn claim(root: &Path) -> Result<Self> {
        fs::create_dir_all(root)?;
        let lease = lock(root).context("此配置已有一个代理会话，请先停止它")?;
        let path = root.join("session.json");
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
        let id = format!("{}-{}", std::process::id(), now.as_nanos());
        Ok(Self {
            path,
            id,
            _lease: lease,
        })
    }

    pub fn publish(&self, report: &Value) -> Result<()> {
        let dir = self.path.parent().context("会话目录无效")?;
        let mut staged = tempfile::NamedTempFile::new_in(dir)?;
        let mut report = report.clone();
        report["session_id"] = Value::from(self.id.clone());
        serde_json::to_writer(staged.as_file_mut(), &report)?;
        staged.persist(&self.path)?;
        Ok(())
    }

    pub fn stop_requested(&self) -> bool {
        fs::read_to_string(self.path.with_file_name(".stop-request"))
            .is_ok_and(|request| request == self.id)
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub fn request_stop(root: &Path) -> Result<bool> {
    let Some(status) = read(root)? else {
        return Ok(false);
    };
    let id = status["session_id"].as_str().context("无法识别当前会话")?;
    let mut staged = tempfile::NamedTempFile::new_in(root)?;
    use io::Write;
    staged.write_all(id.as_bytes())?;
    staged.persist(root.join(".stop-request"))?;
    Ok(true)
}

pub fn proxy(root: &Path) -> Option<String> {
    let active = read(root).ok()??;
    let port = active["desktop_port"]
        .as_u64()
        .or_else(|| active["listeners"][0]["port"].as_u64())?;
    (1024..=65535)
        .contains(&port)
        .then(|| format!("http://127.0.0.1:{port}"))
}

pub fn read(root: &Path) -> Result<Option<Value>> {
    match lock(root) {
        Ok(_) => Ok(None),
        Err(e) if e.raw_os_error() == Some(32) => match fs::read(root.join("session.json")) {
            Ok(bytes) => {
                ensure!(bytes.len() <= 2 * 1024 * 1024, "会话状态无效");
                Ok(Some(serde_json::from_slice(&bytes)?))
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
