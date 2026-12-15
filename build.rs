use embed_manifest::{embed_manifest, manifest::ExecutionLevel, new_manifest};

fn main() {
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        let mut resource = winres::WindowsResource::new();
        resource.set_icon("assets/app.ico");
        resource
            .compile()
            .expect("unable to embed application icon");
    }
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some()
        && std::env::var("PROFILE").as_deref() == Ok("release")
    {
        embed_manifest(
            new_manifest("OvernightDaemon")
                .requested_execution_level(ExecutionLevel::RequireAdministrator),
        )
        .expect("unable to embed manifest");
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/app.ico");
}
