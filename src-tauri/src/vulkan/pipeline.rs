//! Два пайплайна: сетка-фон (без глубины, без culling) и меши (с глубиной + текстура).
use super::mesh::Vertex;
use anyhow::Result;
use ash::vk;
use std::ffi::CString;

const VERT_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/shader_vert.spv"));
const FRAG_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/shader_frag.spv"));
const GRID_VERT_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/grid_vert.spv"));
const GRID_FRAG_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/grid_frag.spv"));

fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule> {
    let code: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    Ok(unsafe {
        device.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&code), None)?
    })
}

fn build(
    device: &ash::Device,
    rp: vk::RenderPass,
    vert: &[u8],
    frag: &[u8],
    push_size: u32,
    vertex_input: Option<(
        vk::VertexInputBindingDescription,
        [vk::VertexInputAttributeDescription; 2],
    )>,
    depth_test: bool,
    set_layouts: &[vk::DescriptorSetLayout],
) -> Result<(vk::Pipeline, vk::PipelineLayout)> {
    let main_name = CString::new("main")?;
    let vs = shader_module(device, vert)?;
    let fs = shader_module(device, frag)?;
    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vs)
            .name(&main_name),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fs)
            .name(&main_name),
    ];

    let mut vi = vk::PipelineVertexInputStateCreateInfo::default();
    let bindings;
    let attrs;
    if let Some((b, a)) = vertex_input {
        bindings = [b];
        attrs = a;
        vi = vi
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attrs);
    }

    let range = vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
        .offset(0)
        .size(push_size);
    let ranges = [range];
    let layout = unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(set_layouts)
                .push_constant_ranges(&ranges),
            None,
        )?
    };

    let ia = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
    let vp = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);
    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .line_width(1.0)
        .cull_mode(vk::CullModeFlags::NONE);
    let ms = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);
    let depth = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(depth_test)
        .depth_write_enable(depth_test)
        .depth_compare_op(vk::CompareOp::LESS);
    let cba = vk::PipelineColorBlendAttachmentState::default().color_write_mask(
        vk::ColorComponentFlags::R
            | vk::ColorComponentFlags::G
            | vk::ColorComponentFlags::B
            | vk::ColorComponentFlags::A,
    );
    let cbas = [cba];
    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&cbas);
    let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

    let pci = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vi)
        .input_assembly_state(&ia)
        .viewport_state(&vp)
        .rasterization_state(&raster)
        .multisample_state(&ms)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(rp)
        .subpass(0);

    let pipeline = unsafe {
        device
            .create_graphics_pipelines(vk::PipelineCache::null(), &[pci], None)
            .map_err(|(_, e)| anyhow::anyhow!("Pipeline: {:?}", e))?[0]
    };
    unsafe {
        device.destroy_shader_module(vs, None);
        device.destroy_shader_module(fs, None);
    }
    Ok((pipeline, layout))
}

/// Меши: push = mvp(64) + color(16) = 80, depth ON, set 0 = текстура
pub fn create_mesh_pipeline(
    device: &ash::Device,
    rp: vk::RenderPass,
) -> Result<(vk::Pipeline, vk::PipelineLayout, vk::DescriptorSetLayout)> {
    // Descriptor set layout: sampler2D в binding 0 для фрагментного шейдера
    let binding = vk::DescriptorSetLayoutBinding::default()
        .binding(0)
        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
        .descriptor_count(1)
        .stage_flags(vk::ShaderStageFlags::FRAGMENT);
    let bindings = [binding];
    let set_layout = unsafe {
        device.create_descriptor_set_layout(
            &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
            None,
        )?
    };
    let sets = [set_layout];
    let (pipeline, layout) = build(
        device,
        rp,
        VERT_SPV,
        FRAG_SPV,
        80,
        Some((
            Vertex::binding_description(),
            Vertex::attribute_descriptions(),
        )),
        true,
        &sets,
    )?;
    Ok((pipeline, layout, set_layout))
}

/// Сетка-фон: push = 96 байт, depth OFF, без descriptor sets
pub fn create_grid_pipeline(
    device: &ash::Device,
    rp: vk::RenderPass,
) -> Result<(vk::Pipeline, vk::PipelineLayout)> {
    build(
        device,
        rp,
        GRID_VERT_SPV,
        GRID_FRAG_SPV,
        96,
        None,
        false,
        &[],
    )
}
