use std::process::Command;

#[test]
fn embedded_guide_matches_the_shipped_text_and_has_a_working_example() {
    let guide = include_str!("../使用说明.md");
    for flag in ["--help", "-h"] {
        let output = Command::new(env!("CARGO_BIN_EXE_svoxel"))
            .arg(flag)
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(output.stdout, guide.as_bytes());
    }

    let (_, example) = guide.split_once("```json").unwrap();
    let (json, _) = example.split_once("```").unwrap();
    let model = svoxel::build(&svoxel::parse(json).unwrap()).unwrap();
    assert_eq!(model.paths[0].closed, Some(true));
}

#[test]
fn version_and_measurement_help_match_the_distributed_files() {
    let version = env!("CARGO_PKG_VERSION");
    let expected = format!("SVoxel {version}");
    assert_eq!(svoxel::VERSION, version);
    assert!(include_str!("../README.md").starts_with(&format!("# {expected}\n")));
    assert!(include_str!("../使用说明.md").starts_with(&format!("# {expected} 使用说明\n")));
    for arg in ["--version", "-V"] {
        let result = Command::new(env!("CARGO_BIN_EXE_svoxel"))
            .arg(arg)
            .output()
            .unwrap();
        assert!(result.status.success());
        assert_eq!(String::from_utf8(result.stdout).unwrap().trim(), expected);
    }
    let result = Command::new(env!("CARGO_BIN_EXE_svoxel"))
        .arg("--measure-help")
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, include_bytes!("../几何测量.md"));
}
