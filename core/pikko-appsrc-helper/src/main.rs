//! `pikko-appsrc-helper`: a short-lived process. One fixed command in, JSON lines out, exit.
//! It reads no stdin and, in a release build, none of our own environment.

mod packagekit;
mod protocol;
mod snap;

#[cfg(target_os = "linux")]
mod flatpak;

use pikko_appsrc::{AppRef, Progress, Source, SourceBackend, SourceError};

/// The Snap source installs the apt package `snapd` through the Ubuntu source, and only on
/// the first Snap install.
impl snap::AptSide for packagekit::PackageKitBackend {
    fn download_size(&self, package: &str) -> Result<u64, SourceError> {
        self.download_size_of(package)
    }
    fn install(
        &self,
        package: &str,
        progress: &mut dyn FnMut(Progress),
    ) -> Result<(), SourceError> {
        let app = AppRef::parse(Source::Apt, package).map_err(|_| SourceError::NotFound)?;
        SourceBackend::install(self, &app, progress)
    }
}

fn backends() -> Vec<Box<dyn SourceBackend>> {
    #[allow(unused_mut)]
    let mut v: Vec<Box<dyn SourceBackend>> = vec![
        Box::new(packagekit::PackageKitBackend::new_for_this_build()),
        Box::new(snap::SnapBackend::new_for_this_build(Box::new(
            packagekit::PackageKitBackend::new_for_this_build(),
        ))),
    ];
    #[cfg(target_os = "linux")]
    v.insert(0, Box::new(flatpak::FlatpakBackend::new()));
    v
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let code = protocol::run(&args, &backends(), &mut out);
    std::process::exit(code);
}
