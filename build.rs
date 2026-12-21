//! Gives the Windows build its icon: `icon/pal-edit.ico` (drawn from
//! `icon/pal-edit.svg`, and `icon/pal-edit-small.svg` at 32 px and below,
//! the tile scaled 1.12 times about the centre: Windows icons fill more of
//! their square than the Apple grid the SVGs follow) becomes icon
//! resource 1, which Windows shows for the file and GPUI loads for the
//! window and the taskbar. The resource file is written
//! here, without a resource compiler, and handed to the MSVC linker.
use std::{env, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon/pal-edit.ico");
    let windows = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows");
    let msvc = env::var("CARGO_CFG_TARGET_ENV").is_ok_and(|e| e == "msvc");
    if !windows || !msvc {
        return;
    }
    let ico = fs::read("icon/pal-edit.ico").expect("icon/pal-edit.ico");
    let res = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR")).join("pal-edit-icon.res");
    fs::write(&res, resources(&ico)).expect("write the icon resource");
    println!("cargo:rustc-link-arg-bins={}", res.display());
}

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// One resource of a .res file, named by number, padded to four bytes.
fn entry(out: &mut Vec<u8>, kind: u16, name: u16, flags: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    for v in [0xffff, kind, 0xffff, name] {
        out.extend_from_slice(&u16::to_le_bytes(v));
    }
    out.extend_from_slice(&0u32.to_le_bytes()); // data version
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&0x0409u16.to_le_bytes()); // language
    out.extend_from_slice(&0u32.to_le_bytes()); // version
    out.extend_from_slice(&0u32.to_le_bytes()); // characteristics
    out.extend_from_slice(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

/// The .ico's images as icon resources 1.., and the group that lists
/// them as icon 1.
fn resources(ico: &[u8]) -> Vec<u8> {
    assert!(ico.len() > 6 && u16_at(ico, 2) == 1, "not an .ico");
    let count = u16_at(ico, 4);
    let mut out = vec![];
    // A .res file opens with an empty resource.
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&[0xff, 0xff, 0, 0, 0xff, 0xff, 0, 0]);
    out.extend_from_slice(&[0; 16]);
    let mut group = vec![];
    group.extend_from_slice(&[0, 0, 1, 0]);
    group.extend_from_slice(&count.to_le_bytes());
    for i in 0..count {
        let at = 6 + 16 * usize::from(i);
        let (size, offset) = (u32_at(ico, at + 8), u32_at(ico, at + 12));
        let data = &ico[offset as usize..(offset + size) as usize];
        entry(&mut out, RT_ICON, i + 1, 0x1010, data);
        group.extend_from_slice(&ico[at..at + 12]);
        group.extend_from_slice(&(i + 1).to_le_bytes());
    }
    entry(&mut out, RT_GROUP_ICON, 1, 0x1030, &group);
    out
}
