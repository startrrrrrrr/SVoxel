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
    assert!(model.paths[0].closed);
}
