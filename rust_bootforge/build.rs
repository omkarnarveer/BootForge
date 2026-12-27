// build.rs — Compiles C++ IMAPI2/IMAPI2FS COM shim + Windows resource file (UAC manifest + 27 OS icons)
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn find_tool(candidates: &[&str]) -> String {
    for &c in candidates {
        if Command::new(c).arg("--version").output().is_ok() {
            return c.to_string();
        }
    }
    candidates[0].to_string()
}

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());

    println!("cargo:rerun-if-changed=native_shim/imapi_com.cpp");
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/app.manifest");
    println!("cargo:rerun-if-env-changed=BOOTFORGE_NO_MANIFEST");
    println!("cargo:rerun-if-env-changed=BOOTFORGE_CONSOLE");

    let gpp = find_tool(&["x86_64-w64-mingw32-g++", "g++"]);
    let ar = find_tool(&["x86_64-w64-mingw32-ar", "ar"]);
    let windres = find_tool(&["x86_64-w64-mingw32-windres", "windres"]);

    // 1. Compile C++ IMAPI2/IMAPI2FS COM shim into static archive libimapi_shim.a
    let cpp = manifest_dir.join("native_shim/imapi_com.cpp");
    let obj = out_dir.join("imapi_com.o");
    let lib = out_dir.join("libimapi_shim.a");

    let status = Command::new(&gpp)
        .args([
            "-O2",
            "-c",
            "-std=c++17",
            "-DUNICODE",
            "-D_UNICODE",
            "-DWIN32_LEAN_AND_MEAN",
            cpp.to_str().unwrap(),
            "-o",
            obj.to_str().unwrap(),
        ])
        .status()
        .expect("Failed to run MinGW-w64 g++ — ensure D:\\DevTools\\mingw64\\bin is on PATH");
    assert!(status.success(), "C++ IMAPI2 shim compilation failed");

    let ar_status = Command::new(&ar)
        .args(["rcs", lib.to_str().unwrap(), obj.to_str().unwrap()])
        .status()
        .expect("Failed to run ar");
    assert!(ar_status.success(), "ar failed");

    println!("cargo:rustc-link-search=native={}", out_dir.display());
    println!("cargo:rustc-link-lib=static=imapi_shim");
    // Statically link C++ & GCC runtimes so BootForge-Rust.exe has ZERO external MinGW DLL dependencies
    println!("cargo:rustc-link-arg=-static-libgcc");
    println!("cargo:rustc-link-arg=-static-libstdc++");
    println!("cargo:rustc-link-lib=static=stdc++");

    // 2. Compile Windows Resource Script (UAC requireAdministrator manifest + app.ico + 27 OS icons)
    // Run windres inside manifest_dir with relative paths so spaces in "Bootable Maker" never break gcc -E preprocessing.
    let res_obj = out_dir.join("app_res.o");
    let mut wr_cmd = Command::new(&windres);
    wr_cmd
        .current_dir(&manifest_dir)
        .args([
            "--input",
            "resources/app.rc",
            "--output",
            res_obj.to_str().unwrap(),
            "--output-format=coff",
            "-Iresources",
        ]);
    if env::var("BOOTFORGE_NO_MANIFEST").is_ok() {
        wr_cmd.arg("-DBF_NO_MANIFEST");
    }
    let wr_status = wr_cmd.status().expect("Failed to run windres");
    assert!(wr_status.success(), "windres failed");
    println!("cargo:rustc-link-arg={}", res_obj.display());

    // 3. Link required Windows system libraries (zero external runtime DLLs!)
    for lib_name in [
        "ole32", "oleaut32", "uuid", "shlwapi", "shell32", "comctl32",
        "comdlg32", "gdi32", "gdiplus", "user32", "advapi32", "bcrypt",
        "dwmapi", "kernel32",
    ] {
        println!("cargo:rustc-link-lib={}", lib_name);
    }

    // GUI subsystem (no black console window popping up behind Rufus GUI)
    if env::var("BOOTFORGE_CONSOLE").is_err() && env::var("BOOTFORGE_NO_MANIFEST").is_err() {
        println!("cargo:rustc-link-arg=-mwindows");
    }
}
