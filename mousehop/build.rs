use shadow_rs::ShadowBuilder;
use std::env;
use std::path::PathBuf;

fn main() {
    ShadowBuilder::builder()
        .deny_const(Default::default())
        .build()
        .expect("shadow build");

    println!("cargo:rerun-if-env-changed=MOUSEHOP_DEV_ICON");

    // Local/dev Windows releases (scripts/build-windows-release.ps1) set
    // MOUSEHOP_DEV_ICON=1 so Explorer/taskbar show the DEV-badged icon.
    // CI and plain `cargo build` leave the env unset → no embedded icon.
    let targeting_windows = env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    if targeting_windows && env::var_os("MOUSEHOP_DEV_ICON").is_some() {
        let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
        let icon = manifest_dir.join("../assets/icons/ico/mousehop-DEV.ico");
        let icon = icon.canonicalize().unwrap_or(icon);
        println!("cargo:rerun-if-changed={}", icon.display());
        let mut res = winresource::WindowsResource::new();
        res.set_icon(icon.to_str().expect("icon path is valid UTF-8"));
        res.compile().expect("embed DEV Windows icon");
    }
}
