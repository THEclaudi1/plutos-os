//! The camera portal: ask the user for access, then get a PipeWire remote.
//! The app never opens /dev/video* itself; the portal decides.

use std::os::fd::OwnedFd;

/// What can go wrong, each with plain words for the person using the app.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CameraError {
    #[error("There's no camera on this computer.")]
    NoCamera,
    #[error("Camera access was turned down. You can allow it in Settings, under Privacy.")]
    Denied,
    #[error("Another app is using the camera.")]
    Busy,
    #[error("No microphone was found, so this will be silent.")]
    NoMic,
    #[error("The camera could not be used: {0}")]
    Other(String),
}

/// An open camera: the PipeWire remote and the camera's node on it.
pub struct Portal {
    pub fd: OwnedFd,
    pub node: u32,
}

/// Behind a trait so a fake can stand in for the desktop portal.
#[async_trait::async_trait]
pub trait CameraPortal: Send + Sync {
    async fn request(&self) -> Result<Portal, CameraError>;
}

/// Ask the real portal.
pub async fn request_camera() -> Result<Portal, CameraError> {
    request_camera_via(&RealPortal).await
}

pub async fn request_camera_via(portal: &dyn CameraPortal) -> Result<Portal, CameraError> {
    portal.request().await
}

/// Turn a portal error into the words above.
pub fn map_portal_error(e: ashpd::Error) -> CameraError {
    match &e {
        ashpd::Error::Response(_) => CameraError::Denied,
        ashpd::Error::Portal(ashpd::PortalError::NotAllowed(_)) => CameraError::Denied,
        _ => {
            let text = e.to_string();
            if text.to_lowercase().contains("busy") {
                CameraError::Busy
            } else {
                CameraError::Other(text)
            }
        }
    }
}

struct RealPortal;

#[async_trait::async_trait]
impl CameraPortal for RealPortal {
    async fn request(&self) -> Result<Portal, CameraError> {
        use ashpd::desktop::camera::Camera;
        let camera = Camera::new().await.map_err(map_portal_error)?;
        if !camera.is_present().await.map_err(map_portal_error)? {
            return Err(CameraError::NoCamera);
        }
        camera
            .request_access(Default::default())
            .await
            .map_err(map_portal_error)?;
        let fd = camera
            .open_pipe_wire_remote(Default::default())
            .await
            .map_err(map_portal_error)?;
        let node = first_camera_node(&fd)?;
        Ok(Portal { fd, node })
    }
}

/// Find the camera on the portal's PipeWire remote. The remote only shows
/// cameras the user allowed, so the first video source is the one.
fn first_camera_node(fd: &OwnedFd) -> Result<u32, CameraError> {
    use gst::prelude::*;
    use gstreamer as gst;
    use std::os::fd::AsFd;

    gst::init().map_err(|e| CameraError::Other(e.to_string()))?;
    let dup = fd
        .as_fd()
        .try_clone_to_owned()
        .map_err(|e| CameraError::Other(e.to_string()))?;
    let factory = gst::DeviceProviderFactory::find("pipewiredeviceprovider")
        .ok_or_else(|| CameraError::Other("PipeWire support is missing".into()))?;
    let provider = factory
        .load()
        .map_err(|e| CameraError::Other(e.to_string()))?
        .get()
        .ok_or_else(|| CameraError::Other("PipeWire support is missing".into()))?;
    // The provider takes the descriptor over, so it gets its own copy.
    provider.set_property("fd", std::os::fd::IntoRawFd::into_raw_fd(dup));
    provider
        .start()
        .map_err(|e| CameraError::Other(e.to_string()))?;
    let found = provider
        .devices()
        .iter()
        .filter(|d| d.has_classes("Video/Source"))
        .find_map(|d| {
            let props = d.properties()?;
            ["object.serial", "node.id", "object.id"]
                .iter()
                .find_map(|k| {
                    props
                        .get::<u64>(*k)
                        .ok()
                        .map(|v| v as u32)
                        .or_else(|| props.get::<&str>(*k).ok().and_then(|s| s.parse().ok()))
                        .or_else(|| props.get::<u32>(*k).ok())
                        .or_else(|| props.get::<i32>(*k).ok().map(|v| v as u32))
                })
        });
    provider.stop();
    found.ok_or(CameraError::NoCamera)
}
