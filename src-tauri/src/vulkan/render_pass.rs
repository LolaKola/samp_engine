use ash::vk;
use anyhow::Result;

pub fn create_render_pass(device: &ash::Device, format: vk::Format) -> Result<vk::RenderPass> {
    let color_att = vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::PRESENT_SRC_KHR);
    let color_ref = vk::AttachmentReference::default()
        .attachment(0)
        .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
    let refs = [color_ref];
    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(&refs);
    let dep = vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE);
    let atts = [color_att];
    let subs = [subpass];
    let deps = [dep];
    let ci = vk::RenderPassCreateInfo::default()
        .attachments(&atts).subpasses(&subs).dependencies(&deps);
    Ok(unsafe { device.create_render_pass(&ci, None)? })
}

pub fn create_framebuffers(
    device: &ash::Device,
    rp: vk::RenderPass,
    views: &[vk::ImageView],
    extent: vk::Extent2D,
) -> Result<Vec<vk::Framebuffer>> {
    views.iter().map(|v| {
        let atts = [*v];
        let ci = vk::FramebufferCreateInfo::default()
            .render_pass(rp).attachments(&atts)
            .width(extent.width).height(extent.height).layers(1);
        Ok(unsafe { device.create_framebuffer(&ci, None)? })
    }).collect()
}