//! 生成 TypeScript 类型：`cargo run -p comic-ipc --bin export-ipc`（或 `./scripts/gen-ipc.sh`）。

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = comic_ipc::generated_dir();
    let names = comic_ipc::export_bindings_to(&dir)?;

    let missing: Vec<&str> = comic_ipc::export::EXPECTED_TYPES
        .iter()
        .copied()
        .filter(|name| !names.contains(name))
        .collect();
    if !missing.is_empty() {
        return Err(format!("以下类型未导出: {missing:?}").into());
    }

    println!(
        "已导出 {} 个 TypeScript 类型到 {}",
        names.len(),
        dir.display()
    );
    println!("{}", names.join(", "));
    Ok(())
}
