fn main() {
    // Build time: the bundled banking policy counts for 90 days from here (src/policy.rs).
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    println!("cargo::rustc-env=GIROCRAB_BUILD_UNIX={now}");
    let config = slint_build::CompilerConfiguration::new().with_style("fluent".into());
    slint_build::compile_with_config("ui/main.slint", config).expect("slint compile");
}
