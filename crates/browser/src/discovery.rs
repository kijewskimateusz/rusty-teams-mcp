use std::path::PathBuf;

pub enum ChromiumBrowser {
    Chrome,
    Chromium,
    Edge,
    Brave,
}

impl ChromiumBrowser {
    pub fn program(self) -> Option<PathBuf> {
        let user_apps =
            directories::BaseDirs::new().map(|dirs| dirs.home_dir().join("Applications"));
        self.find_in(std::iter::once(PathBuf::from("/Applications")).chain(user_apps))
    }

    fn find_in(&self, roots: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
        let bundle = match self {
            Self::Chrome => "Google Chrome",
            Self::Chromium => "Chromium",
            Self::Edge => "Microsoft Edge",
            Self::Brave => "Brave Browser",
        };
        let executable = format!("{bundle}.app/Contents/MacOS/{bundle}");
        roots
            .into_iter()
            .filter(|root| root.is_absolute())
            .map(|root| root.join(&executable))
            .find(|path| path.is_file())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn searches_system_then_user_applications_for_the_selected_bundle() {
        let system = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        let roots = [system.path().to_owned(), user.path().to_owned()];
        for (browser, name) in [
            (ChromiumBrowser::Chrome, "Google Chrome"),
            (ChromiumBrowser::Chromium, "Chromium"),
            (ChromiumBrowser::Edge, "Microsoft Edge"),
            (ChromiumBrowser::Brave, "Brave Browser"),
        ] {
            std::fs::write(system.path().join(name), "").unwrap();
            assert_eq!(browser.find_in(roots.clone()), None);
            for root in roots.iter().rev() {
                let executable = root.join(format!("{name}.app/Contents/MacOS/{name}"));
                std::fs::create_dir_all(executable.parent().unwrap()).unwrap();
                std::fs::write(&executable, "").unwrap();
                assert_eq!(browser.find_in(roots.clone()), Some(executable));
            }
        }
    }
}
