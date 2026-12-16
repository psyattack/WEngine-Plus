//! Windows resources: the application icon and VERSIONINFO.
//!
//! The version is derived from `Cargo.toml` by `winres` (numeric `FILEVERSION`/`PRODUCTVERSION`
//! and the strings Explorer shows), so this file must not carry a second version. The icon source
//! is `assets/logo.svg`; `assets/logo.png` and `assets/logo.ico` are exports and only the `.ico` is
//! consumed here.
//!
//! The compatibility/DPI manifest is supplied by the GPUI platform layer (`gpui`'s default
//! `windows-manifest` feature). `winres` must not embed a second `RT_MANIFEST` resource: two
//! manifests with the same resource id fail the final link and would contradict each other.

fn main() {
    // Track the inputs used here so a version bump or a replaced icon rebuilds the resources.
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/logo.ico");

    #[cfg(windows)]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("assets/logo.ico");
        res.set("ProductName", "WEngine-Plus");
        // Keep the Task Manager / Explorer application name to the product name only. The
        // previous long description ("WEngine-Plus launcher and helper daemon") made the window
        // show up under that whole sentence in Task Manager.
        res.set("FileDescription", "WEngine-Plus");
        res.set("CompanyName", "psyattack");
        res.set("LegalCopyright", "psyattack");
        res.set("OriginalFilename", "WEngine-Plus.exe");
        res.set("InternalName", "WEngine-Plus");
        res.compile().unwrap_or_else(|error| {
            panic!("failed to compile the Windows resources (icon, VERSIONINFO): {error}")
        });
    }
}
