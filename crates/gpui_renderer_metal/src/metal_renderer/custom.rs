use super::*;
use gpui::{AtlasTile, CustomPass, PaintCustom};
use objc2_metal::{MTLSamplerDescriptor, MTLSamplerMinMagFilter, MTLSamplerState, MTLScissorRect};
use std::{collections::HashMap, rc::Rc};

type Pipeline = Retained<ProtocolObject<dyn MTLRenderPipelineState>>;
type Sampler = Retained<ProtocolObject<dyn MTLSamplerState>>;
type Texture = Retained<ProtocolObject<dyn MTLTexture>>;
type Source = &'static str;

#[derive(Default)]
pub(super) struct Cache {
    libraries: HashMap<Source, Retained<ProtocolObject<dyn MTLLibrary>>>,
    pipelines: HashMap<(Source, Source, Source), Pipeline>,
    sampler: Option<Sampler>,
}

struct Draw {
    pipeline: Pipeline,
    uniforms: Box<[f32]>,
    vertices: Box<[f32]>,
    count: usize,
    inputs: [Option<Texture>; 2],
    sampler: Sampler,
}

impl MetalRenderer {
    #[cfg(feature = "headless-renderer")]
    pub fn take_scene_texture(&mut self) -> Option<Retained<ProtocolObject<dyn MTLTexture>>> {
        self.headless_render_target.take()
    }

    #[cfg(feature = "headless-renderer")]
    pub fn set_scene_texture(&mut self, texture: Option<Texture>) {
        self.headless_render_target = texture;
    }

    pub fn for_device(device: &ProtocolObject<dyn MTLDevice>) -> Result<Self> {
        Self::new_internal(device.retain(), None, false, Default::default())
    }

    pub fn paint_custom(
        &mut self,
        scene: &mut Scene,
        pass: CustomPass<'_>,
        input: Option<&ProtocolObject<dyn MTLTexture>>,
    ) -> Result<()> {
        self.paint_inputs(scene, pass, [input.map(Message::retain), None])
    }

    pub fn paint_tiles(
        &mut self,
        scene: &mut Scene,
        pass: CustomPass<'_>,
        tiles: [&AtlasTile; 2],
    ) -> Result<()> {
        let inputs = tiles.map(|tile| self.sprite_atlas.metal_texture(tile.texture_id));
        self.paint_inputs(scene, pass, inputs)
    }

    pub fn paint_inputs(
        &mut self,
        scene: &mut Scene,
        pass: CustomPass<'_>,
        inputs: [Option<Texture>; 2],
    ) -> Result<()> {
        anyhow::ensure!(
            (1..1024).contains(&pass.uniforms.len()) && pass.vertices.len() < 1024,
            "invalid inline data"
        );
        let cache = &mut self.custom;
        let key = (pass.source, pass.vertex, pass.fragment);
        let pipeline = match cache.pipelines.get(&key) {
            Some(pipeline) => pipeline.clone(),
            None => {
                if !cache.libraries.contains_key(pass.source) {
                    let library = self
                        .device
                        .newLibraryWithSource_options_error(&NSString::from_str(pass.source), None)
                        .context("compiling custom shader")?;
                    cache.libraries.insert(pass.source, library);
                }
                let pipeline = pipeline_with_blend(
                    &self.device,
                    &cache.libraries[pass.source],
                    pass.fragment,
                    pass.vertex,
                    pass.fragment,
                    MTLPixelFormat::BGRA8Unorm,
                    Some(MTLBlendFactor::One),
                )?;
                cache.pipelines.insert(key, pipeline.clone());
                pipeline
            }
        };
        if cache.sampler.is_none() {
            let desc = MTLSamplerDescriptor::new();
            desc.setMinFilter(MTLSamplerMinMagFilter::Linear);
            desc.setMagFilter(MTLSamplerMinMagFilter::Linear);
            cache.sampler = self.device.newSamplerStateWithDescriptor(&desc);
        }
        let data = Rc::new(Draw {
            pipeline,
            uniforms: pass.uniforms.into(),
            vertices: pass.vertices.into(),
            count: pass.vertex_count as usize,
            inputs,
            sampler: cache.sampler.clone().context("creating custom sampler")?,
        });
        scene.insert_primitive(PaintCustom {
            order: 0,
            bounds: pass.bounds,
            content_mask: pass.content_mask,
            data,
        });
        Ok(())
    }
}

pub(super) fn draw(
    batch: &[PaintCustom],
    encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    size: Size<DevicePixels>,
    depth: f64,
) {
    let (width, height) = (size.width.0 as u32, size.height.0 as u32);
    encoder.setFrontFacingWinding(objc2_metal::MTLWinding::CounterClockwise);
    for item in batch {
        let Some(draw) = item.data.downcast_ref::<Draw>() else {
            continue;
        };
        let Some([x, y, w, h]) = item.scissor(width, height) else {
            continue;
        };
        let bounds = item.bounds;
        encoder.setScissorRect(MTLScissorRect {
            x: x as _,
            y: y as _,
            width: w as _,
            height: h as _,
        });
        encoder.setViewport(MTLViewport {
            originX: bounds.origin.x.into(),
            originY: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
            znear: depth,
            zfar: depth,
        });
        encoder.setRenderPipelineState(&draw.pipeline);
        unsafe {
            let ptr = ptr::NonNull::from(&*draw.uniforms).cast();
            let length = mem::size_of_val(&*draw.uniforms);
            encoder.setVertexBytes_length_atIndex(ptr, length, 4);
            encoder.setFragmentBytes_length_atIndex(ptr, length, 4);
            if !draw.vertices.is_empty() {
                encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&*draw.vertices).cast(),
                    mem::size_of_val(&*draw.vertices),
                    5,
                );
            }
            for (index, input) in draw.inputs.iter().enumerate() {
                encoder.setFragmentTexture_atIndex(input.as_deref(), index);
            }
            encoder.setFragmentSamplerState_atIndex(Some(&draw.sampler), 0);
            encoder.drawPrimitives_vertexStart_vertexCount(
                MTLPrimitiveType::Triangle,
                0,
                draw.count,
            );
        }
    }
    encoder.setFrontFacingWinding(objc2_metal::MTLWinding::Clockwise);
    encoder.setScissorRect(MTLScissorRect {
        x: 0,
        y: 0,
        width: width as _,
        height: height as _,
    });
}
