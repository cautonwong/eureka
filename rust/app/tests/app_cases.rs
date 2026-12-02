#[test]
fn recorded_cases() {
    trycmd::TestCases::new()
        .register_bin("west", std::path::Path::new(env!("CARGO_BIN_EXE_west")))
        .case("../app-cases/*.toml");
}
