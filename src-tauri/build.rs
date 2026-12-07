use std::process::Command;
use std::path::PathBuf;
use std::env;

fn main() {
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let glslang = env::var("VULKAN_SDK")
        .map(|sdk| PathBuf::from(sdk).join("Bin").join("glslangValidator.exe"))
        .unwrap_or_else(|_| PathBuf::from(r"E:\Programs\VulkanSDK\1.4.363.1\Bin\glslangValidator.exe"));

    if !glslang.exists() {
        panic!("glslangValidator not found: {:?}. Установи Vulkan SDK или переменную VULKAN_SDK", glslang);
    }

    for (input, output) in [
        ("shaders/shader.vert", "shader_vert.spv"),
        ("shaders/shader.frag", "shader_frag.spv"),
        ("shaders/grid.vert", "grid_vert.spv"),
        ("shaders/grid.frag", "grid_frag.spv"),
    ] {
        println!("cargo:rerun-if-changed={}", input);
        let out = out_dir.join(output);
        let status = Command::new(&glslang)
            .args(["-V", "--target-env", "vulkan1.2", "-o", out.to_str().unwrap(), input])
            .status()
            .expect("Failed to run glslangValidator");
        if !status.success() { panic!("Shader compilation failed: {}", input); }
    }

    println!("cargo:rustc-env=SHADER_DIR={}", out_dir.display());
    tauri_build::build()
}