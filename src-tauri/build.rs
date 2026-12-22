use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");

    // Собираем встроенную CompuPhase AMX VM с ABI SA-MP: 32-битный cell.
    // Это обязательно и на 64-битных ОС: разрядность указателя не меняет Pawn ABI.
    let amx_dir = PathBuf::from("vendor/pawn-amx");
    cc::Build::new()
        .file(amx_dir.join("amx.c"))
        .file(amx_dir.join("amxcore.c"))
        .file(amx_dir.join("amxaux.c"))
        .file(amx_dir.join("amx_bridge.c"))
        .include(&amx_dir)
        .include(amx_dir.join("platform"))
        .define("PAWN_CELL_SIZE", "32")
        .define("AMX_NODYNALOAD", None)
        .warnings(false)
        .compile("pawn_amx");

    println!("cargo:rerun-if-changed=vendor/pawn-amx");
    if !cfg!(target_os = "windows") {
        println!("cargo:rustc-link-lib=m");
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("Cargo did not provide OUT_DIR"));

    let glslang_name = if cfg!(windows) {
        "glslangValidator.exe"
    } else {
        "glslangValidator"
    };

    let glslang = if let Some(sdk_dir) = env::var_os("VULKAN_SDK") {
        let bin_dir = if cfg!(windows) { "Bin" } else { "bin" };

        let path = PathBuf::from(sdk_dir).join(bin_dir).join(glslang_name);

        if !path.is_file() {
            panic!(
                "glslangValidator not found: {}. Check VULKAN_SDK.",
                path.display()
            );
        }

        path
    } else {
        // Если VULKAN_SDK не задан, пробуем найти glslangValidator через системный PATH.
        PathBuf::from(glslang_name)
    };

    let shaders = [
        ("shaders/shader.vert", "shader_vert.spv"),
        ("shaders/shader.frag", "shader_frag.spv"),
        ("shaders/gizmo.frag", "gizmo_frag.spv"),
        ("shaders/grid.vert", "grid_vert.spv"),
        ("shaders/grid.frag", "grid_frag.spv"),
    ];

    for (input, output) in shaders {
        println!("cargo:rerun-if-changed={input}");

        let output_path = out_dir.join(output);

        let status = Command::new(&glslang)
            .args(["-V", "--target-env", "vulkan1.2"])
            .arg("-o")
            .arg(&output_path)
            .arg(input)
            .status()
            .unwrap_or_else(|error| {
                panic!(
                    "Failed to launch glslangValidator ({:?}): {}. Install Vulkan SDK, set VULKAN_SDK or add glslangValidator to PATH.",
                    glslang, error
                )
            });

        if !status.success() {
            panic!("Shader compilation failed: {input}");
        }
    }

    println!("cargo:rustc-env=SHADER_DIR={}", out_dir.display());

    tauri_build::build();
}
