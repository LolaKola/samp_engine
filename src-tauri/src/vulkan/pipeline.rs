use ash::vk;
use anyhow::Result;
use std::ffi::CString;

const VERT_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/shader_vert.spv"));
const FRAG_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/shader_frag.spv"));

fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule> {
    let code: Vec<u32> = bytes.chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let ci = vk::ShaderModuleCreateInfo::default().code(&code);
    Ok(unsafe { device.create_shader_module(&ci, None)? })
}

pub fn create_pipeline(
    device: &ash::Device,
    rp: vk::RenderPass,
) -> Result<(vk::Pipeline, vk::PipelineLayout)> {
    let pc_range = vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
        .offset(0)
        .size(96); // mat4 (64) + vec4 (16) + vec4 (16)
    let ranges = [pc_range];
    let layout = unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default().push_constant_ranges(&ranges),
            None,
        )?
    };

    let vert = shader_module(device, VERT_SPV)?;
    let frag = shader_module(device, FRAG_SPV)?;
    let main_name = CString::new("main")?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX).module(vert).name(&main_name),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT).module(frag).name(&main_name),
    ];

    let vi = vk::PipelineVertexInputStateCreateInfo::default(); // вершины генерит шейдер
    let ia = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let vp = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL).line_width(1.0)
        .cull_mode(vk::CullModeFlags::NONE);
    let ms = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let cba = vk::PipelineColorBlendAttachmentState::default()
        .color_write_mask(
            vk::ColorComponentFlags::R | vk::ColorComponentFlags::G
            | vk::ColorComponentFlags::B | vk::ColorComponentFlags::A,
        );
    let cbas = [cba];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&cbas);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let pci = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages).vertex_input_state(&vi).input_assembly_state(&ia)
        .viewport_state(&vp).rasterization_state(&raster).multisample_state(&ms)
        .color_blend_state(&blend).dynamic_state(&dynamic)
        .layout(layout).render_pass(rp).subpass(0);

    let pipeline = unsafe {
        device.create_graphics_pipelines(vk::PipelineCache::null(), &[pci], None)
            .map_err(|(_, e)| anyhow::anyhow!("Pipeline: {:?}", e))?[0]
    };
    unsafe {
        device.destroy_shader_module(vert, None);
        device.destroy_shader_module(frag, None);
    }
    Ok((pipeline, layout))
}