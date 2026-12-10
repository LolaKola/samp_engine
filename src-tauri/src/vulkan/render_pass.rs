use anyhow::Result;
use ash::vk;

use std::ops::Deref;

pub struct RenderPass<'device> {
    device: &'device ash::Device,
    pub handle: vk::RenderPass,
}

impl Drop for RenderPass<'_> {
    fn drop(&mut self) {
        unsafe {
            self.device.destroy_render_pass(self.handle, None);
        }
    }
}

pub struct FramebufferSet<'device> {
    device: &'device ash::Device,
    handles: Vec<vk::Framebuffer>,
}

impl FramebufferSet<'_> {
    pub fn clear(&mut self) {
        for framebuffer in self.handles.drain(..) {
            unsafe {
                self.device.destroy_framebuffer(framebuffer, None);
            }
        }
    }
}

impl Deref for FramebufferSet<'_> {
    type Target = [vk::Framebuffer];

    fn deref(&self) -> &Self::Target {
        &self.handles
    }
}

impl Drop for FramebufferSet<'_> {
    fn drop(&mut self) {
        self.clear();
    }
}

/// Создаёт render pass с color + depth attachments
pub fn create_render_pass<'device>(
    device: &'device ash::Device,
    color_format: vk::Format,
) -> Result<RenderPass<'device>> {
    let color_att = vk::AttachmentDescription::default()
        .format(color_format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::PRESENT_SRC_KHR);

    let depth_att = vk::AttachmentDescription::default()
        .format(vk::Format::D32_SFLOAT)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::DONT_CARE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);

    let color_ref = vk::AttachmentReference::default()
        .attachment(0)
        .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);

    let depth_ref = vk::AttachmentReference::default()
        .attachment(1)
        .layout(vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL);

    let refs = [color_ref];
    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&refs)
        .depth_stencil_attachment(&depth_ref);

    let dep = vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
        )
        .dst_stage_mask(
            vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT
                | vk::PipelineStageFlags::EARLY_FRAGMENT_TESTS,
        )
        .src_access_mask(vk::AccessFlags::empty())
        .dst_access_mask(
            vk::AccessFlags::COLOR_ATTACHMENT_WRITE
                | vk::AccessFlags::DEPTH_STENCIL_ATTACHMENT_WRITE,
        );

    let atts = [color_att, depth_att];
    let subs = [subpass];
    let deps = [dep];
    let ci = vk::RenderPassCreateInfo::default()
        .attachments(&atts)
        .subpasses(&subs)
        .dependencies(&deps);
    let handle = unsafe { device.create_render_pass(&ci, None)? };

    Ok(RenderPass { device, handle })
}

pub fn create_framebuffers<'device>(
    device: &'device ash::Device,
    rp: vk::RenderPass,
    color_views: &[vk::ImageView],
    depth_view: vk::ImageView,
    extent: vk::Extent2D,
) -> Result<FramebufferSet<'device>> {
    let mut result = FramebufferSet {
        device,
        handles: Vec::with_capacity(color_views.len()),
    };

    for color_view in color_views {
        let attachments = [*color_view, depth_view];

        let create_info = vk::FramebufferCreateInfo::default()
            .render_pass(rp)
            .attachments(&attachments)
            .width(extent.width)
            .height(extent.height)
            .layers(1);

        match unsafe { device.create_framebuffer(&create_info, None) } {
            Ok(framebuffer) => result.handles.push(framebuffer),

            Err(error) => {
                // Уже созданные Framebuffer освобождаются при частичной ошибке.
                result.clear();
                return Err(error.into());
            }
        }
    }

    Ok(result)
}
