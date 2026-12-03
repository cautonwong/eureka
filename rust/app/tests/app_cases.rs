#[test]
fn recorded_cases() {
    let dir = tempfile::tempdir().unwrap();
    let global = dir.path().join("global.ini");
    let system = dir.path().join("system.ini");
    std::fs::write(&global, "").unwrap();
    std::fs::write(&system, "").unwrap();

    trycmd::TestCases::new()
        .env("WEST_CONFIG_GLOBAL", global.to_string_lossy())
        .env("WEST_CONFIG_SYSTEM", system.to_string_lossy())
        .register_bin("west", std::path::Path::new(env!("CARGO_BIN_EXE_west")))
        .case("../app-cases/*.toml");
}
