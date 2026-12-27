//! Where `agterm-remote` was run: a folder on this computer, or one in a WSL distro, whose tabs
//! run the Windows program and pass their folder in AGTERM_WSL* (`wsl::scripts::remote_script`).
//! A distro's folders keep their Linux paths; `reach` is where Windows finds one.

use crate::{node, paths};
use agterm_worker::config;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    pub cwd: PathBuf,
    pub home: PathBuf,
    pub distro: Option<String>,
}

impl Place {
    pub fn here() -> std::io::Result<Place> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
        if let (Some(distro), Some(cwd), Some(home)) = (var("AGTERM_WSL"), var("AGTERM_WSL_CWD"), var("AGTERM_WSL_HOME")) {
            // Its copy there is named after the folder, so `..` could name one outside agterm-tasks.
            if !cwd.starts_with('/') || cwd.split('/').any(|part| part == "..") {
                return Err(std::io::Error::other(format!("{cwd} isn't a full path in {distro}")));
            }
            return Ok(Place { cwd: cwd.into(), home: home.into(), distro: Some(distro) });
        }
        Ok(Place { cwd: std::env::current_dir()?, home: config::home(), distro: None })
    }

    /// This computer's name for the other one's copies; a distro's are its own, since
    /// ~/code/shop there isn't this PC's code\shop.
    pub fn client(&self) -> String {
        match &self.distro {
            Some(distro) => format!("{}-{distro}", config::computer_name()),
            None => config::computer_name(),
        }
    }

    pub fn reach(&self, path: &Path) -> PathBuf {
        match &self.distro {
            Some(distro) => paths::from_wsl(&path.to_string_lossy(), distro),
            None => path.into(),
        }
    }

    /// The repo around `cwd`, or `cwd` itself; None for the home folder or one above it.
    pub fn project(&self) -> Option<PathBuf> {
        let root = self.cwd.ancestors().find(|d| self.reach(d).join(".git").exists()).filter(|d| !self.home.starts_with(d)).unwrap_or(&self.cwd);
        (!self.home.starts_with(root)).then(|| root.to_path_buf())
    }

    /// Runs git in `folder`, the distro's own in WSL; None when it can't be started.
    pub fn git(&self, folder: &Path, args: &[&str], input: Vec<u8>) -> Option<(bool, Vec<u8>)> {
        let mut command = match &self.distro {
            Some(distro) => {
                let mut wsl = Command::new("wsl.exe");
                wsl.args(["-d", distro, "--cd", "/", "-e", "git"]);
                wsl
            }
            None => Command::new(crate::changes::native_git()?),
        };
        let mut child = node::hidden(&mut command).arg("-C").arg(folder).args(args)
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut feed = child.stdin.take()?;
        let writing = std::thread::spawn(move || feed.write_all(&input));
        let out = child.wait_with_output().ok()?;
        let _ = writing.join();
        Some((out.status.success(), out.stdout))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_home_folder_is_never_the_project() {
        let place = |cwd: &str| Place { cwd: cwd.into(), home: "/home/me".into(), distro: Some("Ubuntu".into()) };
        assert_eq!(place("/home/me").project(), None);
        assert_eq!(place("/home").project(), None);
        assert_eq!(place("/home/me/x").project(), Some("/home/me/x".into()));
        assert!(place("/x").client().ends_with("-Ubuntu"));
    }
}
