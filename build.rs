use embed_manifest::{embed_manifest, manifest::ExecutionLevel, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winres::WindowsResource::new();
        resource.set_icon("assets/app.ico");
        resource
            .compile()
            .expect("unable to embed application icon");
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        // The manifest enables Common Controls v6, which TaskDialogIndirect
        // needs. Only release binaries request elevation so tests can run
        // from a non-elevated terminal.
        let level = if std::env::var("PROFILE").as_deref() == Ok("release") {
            ExecutionLevel::RequireAdministrator
        } else {
            ExecutionLevel::AsInvoker
        };
        embed_manifest(new_manifest("OvernightDaemon").requested_execution_level(level))
            .expect("unable to embed manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app.ico");
}
