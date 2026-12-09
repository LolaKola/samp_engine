
use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-env-changed=VULKAN_SDK");

    let out_dir = PathBuf::from(
        env::var_os("OUT_DIR")
            .expect("Cargo did not provide OUT_DIR"),
    );

    let glslang_name = if cfg!(windows) {
        "glslangValidator.exe"
    } else {
        "glslangValidator"
    };

    let glslang = if let Some(sdk_dir) = env::var_os("VULKAN_SDK") {
        let bin_dir = if cfg!(windows) { "Bin" } else { "bin" };

        let path = PathBuf::from(sdk_dir)
            .join(bin_dir)
            .join(glslang_name);

        if !path.is_file() {
            panic!(
                "glslangValidator not found: {}. Check VULKAN_SDK.",
                path.display()
            );
        }

        path
    } else {
        // Если VULKAN_SDK не задан, пробуем найти
        // glslangValidator через системный PATH.
        PathBuf::from(glslang_name)
    };

    let shaders = [
        ("shaders/shader.vert", "shader_vert.spv"),
        ("shaders/shader.frag", "shader_frag.spv"),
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
                    "Failed to launch glslangValidator ({:?}): {}. \
                     Install Vulkan SDK, set VULKAN_SDK or add \
                     glslangValidator to PATH.",
                    glslang,
                    error
                )
            });

        if !status.success() {
            panic!("Shader compilation failed: {input}");
        }
    }

    println!("cargo:rustc-env=SHADER_DIR={}", out_dir.display());

    tauri_build::build();
}
