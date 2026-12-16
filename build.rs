fn main() {
    #[cfg(feature = "legacy-slint")]
    slint_build::compile_with_config(
        "ui/workspace.slint",
        slint_build::CompilerConfiguration::new().with_style("fluent-light".into()),
    )
    .expect("compile the TelystaScribe interface");
}
