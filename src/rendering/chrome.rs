use crate::ui::chrome::Scene;

pub(super) fn pipeline(device: &wgpu::Device, format: wgpu::TextureFormat) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Antialiased UI shapes"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/chrome.wgsl").into()),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("UI edge coverage"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[wgpu::VertexBufferLayout {
                array_stride: 24,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x4],
            }],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

pub(super) fn vertices(scene: &Scene, width: u32, height: u32) -> Vec<u8> {
    let mut vertices = Vec::with_capacity(scene.triangles.len() * 3 * 24);
    for triangle in &scene.triangles {
        for ([x, y], coverage) in triangle.points.iter().zip(triangle.coverage) {
            for value in [
                2.0 * x / width as f32 - 1.0,
                1.0 - 2.0 * y / height as f32,
                f32::from(triangle.color[0]) / 255.0,
                f32::from(triangle.color[1]) / 255.0,
                f32::from(triangle.color[2]) / 255.0,
                coverage,
            ] {
                vertices.extend_from_slice(&value.to_ne_bytes());
            }
        }
    }
    vertices
}
