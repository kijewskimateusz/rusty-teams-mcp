use std::path::PathBuf;

pub enum ChromiumBrowser {
    Chrome,
    Chromium,
    Edge,
    Brave,
}

impl ChromiumBrowser {
    pub fn program(self) -> Option<PathBuf> {
        let (bundle, names): (&str, &[&str]) = match self {
            Self::Chrome => (
                "Google Chrome",
                &["google-chrome", "google-chrome-stable", "chrome"],
            ),
            Self::Chromium => ("Chromium", &["chromium", "chromium-browser"]),
            Self::Edge => (
                "Microsoft Edge",
                &["microsoft-edge", "microsoft-edge-stable"],
            ),
            Self::Brave => (
                "Brave Browser",
                &["brave", "brave-browser", "brave-browser-stable"],
            ),
        };

        if cfg!(target_os = "macos") {
            let user_apps =
                directories::BaseDirs::new().map(|dirs| dirs.home_dir().join("Applications"));
            let roots = std::iter::once(PathBuf::from("/Applications")).chain(user_apps);
            find_in(roots, &[&format!("{bundle}.app/Contents/MacOS/{bundle}")])
        } else {
            // A Windows browser under WSL cannot use the inherited Unix pipe.
            if std::fs::read_to_string("/proc/version")
                .is_ok_and(|version| version.to_ascii_lowercase().contains("microsoft"))
            {
                return None;
            }
            let path = std::env::var_os("PATH").unwrap_or_default();
            find_in(std::env::split_paths(&path), names)
        }
    }
}

fn find_in(roots: impl Iterator<Item = PathBuf>, names: &[&str]) -> Option<PathBuf> {
    let roots: Vec<_> = roots.filter(|root| root.is_absolute()).collect();
    names.iter().find_map(|name| {
        roots
            .iter()
            .map(|root| root.join(name))
            .find(|path| path.is_file())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_program_priority_and_only_uses_absolute_paths() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let stable = second.path().join("google-chrome");
        std::fs::write(&stable, "").unwrap();
        std::fs::write(first.path().join("chrome"), "").unwrap();
        let roots = [first.path().to_owned(), second.path().to_owned()].into_iter();
        assert_eq!(find_in(roots, &["google-chrome", "chrome"]), Some(stable));
        assert_eq!(
            find_in([PathBuf::from(".")].into_iter(), &["Cargo.toml"]),
            None
        );
    }

    #[test]
    fn searches_system_then_user_applications_for_the_selected_bundle() {
        let system = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let bundle = "Microsoft Edge.app/Contents/MacOS/Microsoft Edge";
        let roots = [system.path().to_owned(), user.path().to_owned()];
        for root in roots.iter().rev() {
            let executable = root.join(bundle);
            std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
            std::fs::write(&executable, "").unwrap();
            assert_eq!(
                find_in(roots.clone().into_iter(), &[bundle]),
                Some(executable)
            );
        }
    }
}
