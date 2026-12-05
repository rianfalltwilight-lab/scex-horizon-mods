//! 只在测试里编译：盯着 AGENTS.md / PORTING.md 的“每个文件 600 行以内”。
//!
//! 这次会话的工具数不了行数（只能跑 cargo），所以用一条测试来数；它同时防止以后的文件又长回去。

use std::path::{Path, PathBuf};

/// 一个源文件最多这么多行。
const MAXIMUM_LINES: usize = 600;

/// 还没拆的旧文件（相对 `src/`）。拆完一个删一个；不在这里的文件超了测试就失败，在这里的文件
/// 已经不超了测试也失败（提醒把它从这里删掉）。
const KNOWN_LONG: &[&str] = &[];

fn collect(directory: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, out);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_source_file_is_longer_than_600_lines() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    collect(&root, &mut files);
    assert!(files.len() > 50, "src/ 没扫到：{}", root.display());
    let mut long: Vec<String> = Vec::new();
    let mut still_long: Vec<String> = Vec::new();
    for file in &files {
        let lines = std::fs::read_to_string(file).map_or(0, |text| text.lines().count());
        if lines > MAXIMUM_LINES {
            let name = file.strip_prefix(&root).unwrap_or(file);
            let name = name.to_string_lossy().replace('\\', "/");
            if KNOWN_LONG.contains(&name.as_str()) {
                still_long.push(name);
            } else {
                long.push(format!("{name}: {lines}"));
            }
        }
    }
    long.sort();
    assert!(long.is_empty(), "超过 {MAXIMUM_LINES} 行的文件：{long:#?}");
    let split: Vec<&&str> = KNOWN_LONG
        .iter()
        .filter(|name| !still_long.iter().any(|long| long == **name))
        .collect();
    assert!(
        split.is_empty(),
        "已经拆好了，从 KNOWN_LONG 里删掉：{split:#?}"
    );
}
