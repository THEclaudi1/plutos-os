//! Test tool for `t_pap_interim.sh`: writes, to stdout, what a surface sends
//! on the stage 2 interim socket first (`[u32 tag][u32 len][frame]` each,
//! little endian): its Hello naming the app, then a snapshot of a window
//! named ROOT holding a "New note" button with key `notes.new`. The rig's
//! practice app replays the bytes from its own process.
//!
//!   cargo run -p pikko-input-helper --example interim_frames -- APP_ID ROOT [TAG]

use std::io::Write;

use pap_schema::{Body, StringTable, encode_frame, encode_parts, pb};
use pap_tree::{Mirror, Node, Role, States};

fn message(tag: u32, frame: &[u8]) -> Vec<u8> {
    let mut out = tag.to_le_bytes().to_vec();
    out.extend(u32::try_from(frame.len()).unwrap_or(u32::MAX).to_le_bytes());
    out.extend_from_slice(frame);
    out
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (app, root) = match (args.first(), args.get(1)) {
        (Some(a), Some(r)) if args.len() <= 3 => (a.clone(), r.clone()),
        _ => {
            eprintln!("interim_frames APP_ID ROOT [TAG]");
            return std::process::ExitCode::from(2);
        }
    };
    let tag: u32 = args.get(2).and_then(|t| t.parse().ok()).unwrap_or(1);
    let hello = encode_frame(
        1,
        0,
        &Body::Hello(pb::Hello {
            features: vec![
                "snapshot_parts".into(),
                "text_delta".into(),
                format!("app_id={app}"),
            ],
        }),
    );
    let nodes = vec![
        Node {
            name: root,
            children: vec![2],
            ..Node::new(1, Role::Window)
        },
        Node {
            name: "New note".into(),
            key: Some("notes.new".into()),
            states: States::ENABLED,
            actions: vec![1],
            ..Node::new(2, Role::Button)
        },
    ];
    let tree = Mirror::from_tree(0, 1, nodes, None);
    let parts = tree.to_snapshot(&mut StringTable::default());
    let mut out = message(tag, &hello);
    for f in encode_parts(1, &parts) {
        out.extend(message(tag, &f));
    }
    match std::io::stdout().write_all(&out) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::from(1),
    }
}
