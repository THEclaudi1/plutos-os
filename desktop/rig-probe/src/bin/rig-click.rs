//! rig-click X Y [WIDTH HEIGHT]: one left click at (X, Y) in the output
//! layout (default 1440×900), through the compositor's virtual pointer
//! (zwlr_virtual_pointer_v1), as a person's click would arrive. For session
//! tests only; never packaged.

use wayland_client::protocol::{wl_pointer, wl_registry};
use wayland_client::{Connection, Dispatch, QueueHandle};
use wayland_protocols_wlr::virtual_pointer::v1::client::{
    zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1,
    zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1,
};

/// Linux `BTN_LEFT`.
const BTN_LEFT: u32 = 0x110;

#[derive(Default)]
struct State {
    manager: Option<ZwlrVirtualPointerManagerV1>,
}

impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        state: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
            && interface == "zwlr_virtual_pointer_manager_v1"
        {
            state.manager = Some(registry.bind(name, 1, qh, ()));
        }
    }
}

impl Dispatch<ZwlrVirtualPointerManagerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrVirtualPointerManagerV1,
        _: <ZwlrVirtualPointerManagerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<ZwlrVirtualPointerV1, ()> for State {
    fn event(
        _: &mut Self,
        _: &ZwlrVirtualPointerV1,
        _: <ZwlrVirtualPointerV1 as wayland_client::Proxy>::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<u32> = std::env::args()
        .skip(1)
        .map(|a| a.parse())
        .collect::<Result<_, _>>()?;
    let (x, y, w, h) = match args[..] {
        [x, y] => (x, y, 1440, 900),
        [x, y, w, h] => (x, y, w, h),
        _ => return Err("usage: rig-click X Y [WIDTH HEIGHT]".into()),
    };
    let conn = Connection::connect_to_env()?;
    let mut queue = conn.new_event_queue();
    let qh = queue.handle();
    conn.display().get_registry(&qh, ());
    let mut state = State::default();
    queue.roundtrip(&mut state)?;
    let manager = state
        .manager
        .take()
        .ok_or("the compositor has no virtual pointer")?;
    let pointer = manager.create_virtual_pointer(None, &qh, ());
    let pause = || std::thread::sleep(std::time::Duration::from_millis(50));
    pointer.motion_absolute(0, x, y, w, h);
    pointer.frame();
    queue.roundtrip(&mut state)?;
    pause();
    pointer.button(1, BTN_LEFT, wl_pointer::ButtonState::Pressed);
    pointer.frame();
    queue.roundtrip(&mut state)?;
    pause();
    pointer.button(2, BTN_LEFT, wl_pointer::ButtonState::Released);
    pointer.frame();
    queue.roundtrip(&mut state)?;
    pointer.destroy();
    queue.roundtrip(&mut state)?;
    Ok(())
}
