//! Два пайплайна: сетка-фон (без глубины, без culling) и меши (с глубиной + текстура).
use super::mesh::Vertex;
use anyhow::Result;
use ash::vk;
use std::ffi::CString;

const VERT_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/shader_vert.spv"));
const FRAG_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/shader_frag.spv"));
const GIZMO_FRAG_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/gizmo_frag.spv"));
const GRID_VERT_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/grid_vert.spv"));
const GRID_FRAG_SPV: &[u8] = include_bytes!(concat!(env!("SHADER_DIR"), "/grid_frag.spv"));

struct ShaderModuleGuard<'device> {
    device: &'device ash::Device,
    handle: vk::ShaderModule,
}

impl Drop for ShaderModuleGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_shader_module(self.handle, None);
        }
    }
}

struct PipelineLayoutGuard<'device> {
    device: &'device ash::Device,
    handle: vk::PipelineLayout,
}

impl Drop for PipelineLayoutGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_pipeline_layout(self.handle, None);
        }
    }
}

struct DescriptorSetLayoutGuard<'device> {
    device: &'device ash::Device,
    handle: vk::DescriptorSetLayout,
}

impl Drop for DescriptorSetLayoutGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_descriptor_set_layout(self.handle, None);
        }
    }
}

pub struct GraphicsPipeline<'device> {
    device: &'device ash::Device,
    pub pipeline: vk::Pipeline,
    pub layout: vk::PipelineLayout,
    pub descriptor_set_layout: Option<vk::DescriptorSetLayout>,
}

impl Drop for GraphicsPipeline<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_pipeline(self.pipeline, None);
            self.device.destroy_pipeline_layout(self.layout, None);

            if let Some(layout) = self.descriptor_set_layout {
                self.device.destroy_descriptor_set_layout(layout, None);
            }
        }
    }
}

fn shader_module(device: &ash::Device, bytes: &[u8]) -> Result<vk::ShaderModule> {
    if bytes.is_empty() || bytes.len() % 4 != 0 {
        anyhow::bail!("Некорректный размер SPIR-V shader module");
    }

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

    let vs = ShaderModuleGuard {
        device,
        handle: shader_module(device, vert)?,
    };

    let fs = ShaderModuleGuard {
        device,
        handle: shader_module(device, frag)?,
    };

    let stages = [
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::VERTEX)
            .module(vs.handle)
            .name(&main_name),
        vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::FRAGMENT)
            .module(fs.handle)
            .name(&main_name),
    ];

    let mut vertex_state = vk::PipelineVertexInputStateCreateInfo::default();

    let bindings;
    let attributes;

    if let Some((binding, attrs)) = vertex_input {
        bindings = [binding];
        attributes = attrs;

        vertex_state = vertex_state
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attributes);
    }

    let push_range = vk::PushConstantRange::default()
        .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
        .offset(0)
        .size(push_size);

    let push_ranges = [push_range];

    let layout = unsafe {
        device.create_pipeline_layout(
            &vk::PipelineLayoutCreateInfo::default()
                .set_layouts(set_layouts)
                .push_constant_ranges(&push_ranges),
            None,
        )?
    };

    // PipelineLayout будет освобождён при любой ошибке.
    let layout_guard = PipelineLayoutGuard {
        device,
        handle: layout,
    };

    let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
        .topology(vk::PrimitiveTopology::TRIANGLE_LIST);

    let viewport = vk::PipelineViewportStateCreateInfo::default()
        .viewport_count(1)
        .scissor_count(1);

    let raster = vk::PipelineRasterizationStateCreateInfo::default()
        .polygon_mode(vk::PolygonMode::FILL)
        .line_width(1.0)
        .cull_mode(vk::CullModeFlags::NONE);

    let multisample = vk::PipelineMultisampleStateCreateInfo::default()
        .rasterization_samples(vk::SampleCountFlags::TYPE_1);

    let depth = vk::PipelineDepthStencilStateCreateInfo::default()
        .depth_test_enable(depth_test)
        .depth_write_enable(depth_test)
        .depth_compare_op(vk::CompareOp::LESS);

    let color_attachment = vk::PipelineColorBlendAttachmentState::default().color_write_mask(
        vk::ColorComponentFlags::R
            | vk::ColorComponentFlags::G
            | vk::ColorComponentFlags::B
            | vk::ColorComponentFlags::A,
    );

    let color_attachments = [color_attachment];

    let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&color_attachments);

    let dynamic_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];

    let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dynamic_states);

    let create_info = vk::GraphicsPipelineCreateInfo::default()
        .stages(&stages)
        .vertex_input_state(&vertex_state)
        .input_assembly_state(&assembly)
        .viewport_state(&viewport)
        .rasterization_state(&raster)
        .multisample_state(&multisample)
        .depth_stencil_state(&depth)
        .color_blend_state(&blend)
        .dynamic_state(&dynamic)
        .layout(layout)
        .render_pass(rp)
        .subpass(0);

    let mut pipelines = match unsafe {
        device.create_graphics_pipelines(vk::PipelineCache::null(), &[create_info], None)
    } {
        Ok(pipelines) => pipelines,

        Err((partial_pipelines, error)) => {
            // Vulkan может вернуть частично созданные Pipeline.
            for pipeline in partial_pipelines {
                unsafe {
                    device.destroy_pipeline(pipeline, None);
                }
            }

            return Err(anyhow::anyhow!(
                "Не удалось создать Graphics Pipeline: {error:?}"
            ));
        }
    };

    let Some(pipeline) = pipelines.pop() else {
        anyhow::bail!("Vulkan не вернул созданный Graphics Pipeline");
    };

    // На случай неожиданного количества дополнительных объектов.
    for extra in pipelines {
        unsafe {
            device.destroy_pipeline(extra, None);
        }
    }

    // ShaderModule автоматически уничтожатся при выходе из функции.
    // PipelineLayout передаём вызывающему коду.
    let pipeline_layout = layout_guard.handle;
    std::mem::forget(layout_guard);

    Ok((pipeline, pipeline_layout))
}

/// Меши: push = mvp(64) + color(16) = 80, depth ON, set 0 = текстура
pub fn create_mesh_pipeline<'device>(
    device: &'device ash::Device,
    rp: vk::RenderPass,
) -> Result<GraphicsPipeline<'device>> {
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

    let set_layout_guard = DescriptorSetLayoutGuard {
        device,
        handle: set_layout,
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

    let descriptor_layout = set_layout_guard.handle;
    std::mem::forget(set_layout_guard);

    Ok(GraphicsPipeline {
        device,
        pipeline,
        layout,
        descriptor_set_layout: Some(descriptor_layout),
    })
}

/// Gizmo: push = mvp(64) + solid color(16), depth test/write OFF, без текстур и descriptor sets.
pub fn create_gizmo_pipeline<'device>(
    device: &'device ash::Device,
    rp: vk::RenderPass,
) -> Result<GraphicsPipeline<'device>> {
    let (pipeline, layout) = build(
        device,
        rp,
        VERT_SPV,
        GIZMO_FRAG_SPV,
        80,
        Some((
            Vertex::binding_description(),
            Vertex::attribute_descriptions(),
        )),
        false,
        &[],
    )?;

    Ok(GraphicsPipeline {
        device,
        pipeline,
        layout,
        descriptor_set_layout: None,
    })
}

/// Сетка-фон: push = 96 байт, depth OFF, без descriptor sets
pub fn create_grid_pipeline<'device>(
    device: &'device ash::Device,
    rp: vk::RenderPass,
) -> Result<GraphicsPipeline<'device>> {
    let (pipeline, layout) = build(
        device,
        rp,
        GRID_VERT_SPV,
        GRID_FRAG_SPV,
        96,
        None,
        false,
        &[],
    )?;

    Ok(GraphicsPipeline {
        device,
        pipeline,
        layout,
        descriptor_set_layout: None,
    })
}
