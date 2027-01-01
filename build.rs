use std::{env, fs, path::PathBuf, process::Command};

// 常规 PowerShell 不一定加载了 VS 开发环境，优先使用已安装的 x64 SDK。
fn resource_compiler() -> PathBuf {
    if let Some(root) = env::var_os("ProgramFiles(x86)") {
        let bin = PathBuf::from(root).join(r"Windows Kits\10\bin");
        if let Ok(entries) = fs::read_dir(bin) {
            if let Some(rc) = entries
                .flatten()
                .map(|entry| entry.path().join(r"x64\rc.exe"))
                .filter(|file| file.is_file())
                .max()
            {
                return rc;
            }
        }
    }
    PathBuf::from("rc.exe")
}

fn main() {
    // COM entry points are exported by name but do not belong in an import library.
    println!("cargo:rerun-if-changed=driver.def");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let root = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        println!("cargo:rustc-cdylib-link-arg=/DEF:{root}/driver.def");
        println!("cargo:rerun-if-changed=driver.rc");
        println!("cargo:rerun-if-changed=Cargo.toml");
        // 文件属性和宿主接口统一从 Cargo 版本生成，沿用每段一个字节的 ASIO 编码。
        let version = env::var("CARGO_PKG_VERSION").unwrap();
        let mut code = 0u32;
        for part in version.split('.') {
            code = (code << 8) | u32::from(part.parse::<u8>().unwrap());
        }
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        // MSI 仅安装 DLL，将许可文件作为独立资源一同交付。
        for notice in ["LICENSE", "THIRD_PARTY_NOTICES.txt"] {
            println!("cargo:rerun-if-changed={notice}");
            fs::copy(notice, out.join(notice)).unwrap();
        }
        fs::write(out.join("version.rs"), code.to_string()).unwrap();
        let source = fs::read_to_string("driver.rc")
            .unwrap()
            .replace("@NUMBERS@", &version.replace('.', ","))
            .replace("@VERSION@", &version);
        fs::write(out.join("version.rc"), source).unwrap();
        let result = Command::new(resource_compiler())
            .current_dir(&out)
            .args(["/nologo", "/fo", "version.res", "version.rc"])
            .status()
            .expect("Windows SDK resource compiler required");
        assert!(result.success(), "Version resource compilation failed");
        println!(
            "cargo:rustc-cdylib-link-arg={}",
            out.join("version.res").display()
        );
        // 链接器调试目录只写符号文件名，避免携带构建机器的路径。
        println!("cargo:rustc-cdylib-link-arg=/PDBALTPATH:%_PDB%");
    }
}
