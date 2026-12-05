//! Compiles the WESL shaders to WGSL at build time.

/// Entry-point shaders; modules they import are found by WESL itself.
const SHADERS: &[&str] = &["sprite"];

fn main() {
    for shader in SHADERS {
        let result = wesl::Compiler::default()
            .compile(format!("src/shaders/{shader}.wesl"))
            .inspect_err(|e| eprintln!("{e}"))
            .expect("WESL compilation failed");
        result.emit_rerun_if_changed();
        result.write_artifact(shader);
    }
}
