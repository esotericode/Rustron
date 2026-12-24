//! The graphics chip, through SDL's GPU interface (Vulkan on Linux).
//! One draw call per layer. The blur runs only while a dialog is open.
use crate::canvas::{Canvas, Shape};
use anyhow::{Result, anyhow, ensure};
use sdl3::sys::{everything::*, video::SDL_Window};
use std::{mem::size_of, ptr};

macro_rules! code {
    ($name:literal) => {
        include_bytes!(concat!("../shaders/", $name, ".spv"))
    };
}
fn error(what: &str) -> anyhow::Error {
    anyhow!("{what}: {}", sdl3::get_error())
}
fn check<T>(p: *mut T, what: &str) -> Result<*mut T> {
    if p.is_null() { Err(error(what)) } else { Ok(p) }
}
/// Memory on the graphics chip with a second buffer to fill it from.
struct Store {
    usage: SDL_GPUBufferUsageFlags,
    buffer: *mut SDL_GPUBuffer,
    transfer: *mut SDL_GPUTransferBuffer,
    size: u32,
    /// How much of a growing list is already there.
    sent: usize,
}
impl Store {
    fn new(usage: SDL_GPUBufferUsageFlags) -> Self {
        Self {
            usage,
            buffer: ptr::null_mut(),
            transfer: ptr::null_mut(),
            size: 0,
            sent: 0,
        }
    }
}
struct Targets {
    size: (u32, u32),
    /// Full size, then a half, a quarter and an eighth.
    steps: [*mut SDL_GPUTexture; 4],
}
/// A frame the screen is ready to take.
pub struct Frame {
    commands: *mut SDL_GPUCommandBuffer,
    texture: *mut SDL_GPUTexture,
    pub w: u32,
    pub h: u32,
}
/// How the menu looks behind a dialog.
#[derive(Clone, Copy, Default)]
pub struct Veil {
    pub blur: f32,
    pub dark: f32,
}
pub struct Gpu {
    device: *mut SDL_GPUDevice,
    window: *mut SDL_Window,
    /// The window has pictures to draw into.
    ready: bool,
    format: SDL_GPUTextureFormat,
    shapes: *mut SDL_GPUGraphicsPipeline,
    down: *mut SDL_GPUGraphicsPipeline,
    up: *mut SDL_GPUGraphicsPipeline,
    mix: *mut SDL_GPUGraphicsPipeline,
    sampler: *mut SDL_GPUSampler,
    list: Store,
    curves: Store,
    bands: Store,
    targets: Option<Targets>,
    pub back: [f32; 3],
    /// What the timing test draws into.
    #[cfg(test)]
    canvas: Option<((u32, u32), *mut SDL_GPUTexture)>,
}
/// Get pictures to draw into for a window.
unsafe fn claim(device: *mut SDL_GPUDevice, window: *mut SDL_Window) -> Result<()> {
    unsafe {
        ensure!(
            SDL_ClaimWindowForGPUDevice(device, window),
            error("Cannot draw in the window")
        );
        // Wait for the TV, and never prepare more than the next frame.
        SDL_SetGPUSwapchainParameters(
            device,
            window,
            SDL_GPU_SWAPCHAINCOMPOSITION_SDR,
            SDL_GPU_PRESENTMODE_VSYNC,
        );
        SDL_SetGPUAllowedFramesInFlight(device, 1);
    }
    Ok(())
}
// SAFETY for this file: every pointer comes from SDL, is checked for null when
// it is made, belongs to `device` and is only used on the thread that made it.
// Structs passed to SDL are filled completely and outlive the call.
impl Gpu {
    /// Without a window, frames can only be captured.
    pub fn new(window: Option<&sdl3::video::Window>, back: [f32; 3]) -> Result<Self> {
        unsafe {
            let device = check(
                SDL_CreateGPUDevice(SDL_GPU_SHADERFORMAT_SPIRV, false, ptr::null()),
                "No Vulkan graphics",
            )?;
            let window = window.map_or(ptr::null_mut(), |w| w.raw());
            let mut format = SDL_GPU_TEXTUREFORMAT_B8G8R8A8_UNORM;
            if !window.is_null() {
                claim(device, window)?;
                format = SDL_GetGPUSwapchainTextureFormat(device, window);
            }
            let sampler = SDL_GPUSamplerCreateInfo {
                min_filter: SDL_GPU_FILTER_LINEAR,
                mag_filter: SDL_GPU_FILTER_LINEAR,
                address_mode_u: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
                address_mode_v: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
                address_mode_w: SDL_GPU_SAMPLERADDRESSMODE_CLAMP_TO_EDGE,
                ..Default::default()
            };
            let mut gpu = Self {
                device,
                window,
                ready: !window.is_null(),
                format,
                shapes: ptr::null_mut(),
                down: ptr::null_mut(),
                up: ptr::null_mut(),
                mix: ptr::null_mut(),
                sampler: check(SDL_CreateGPUSampler(device, &sampler), "Sampler")?,
                list: Store::new(SDL_GPU_BUFFERUSAGE_VERTEX),
                curves: Store::new(SDL_GPU_BUFFERUSAGE_GRAPHICS_STORAGE_READ),
                bands: Store::new(SDL_GPU_BUFFERUSAGE_GRAPHICS_STORAGE_READ),
                targets: None,
                back,
                #[cfg(test)]
                canvas: None,
            };
            let full = code!("full.vert");
            gpu.shapes = gpu.pipeline((code!("ui.vert"), 1), (code!("ui.frag"), 0, 2, 0), true)?;
            gpu.down = gpu.pipeline((full, 0), (code!("down.frag"), 1, 0, 0), false)?;
            gpu.up = gpu.pipeline((full, 0), (code!("up.frag"), 1, 0, 0), false)?;
            gpu.mix = gpu.pipeline((full, 0), (code!("mix.frag"), 2, 0, 1), false)?;
            Ok(gpu)
        }
    }
    /// Call before the window hides. Gamescope keeps the pictures of a hidden
    /// window, and waiting for one of them later would never end.
    pub fn leave(&mut self) {
        self.drop_targets();
        if std::mem::take(&mut self.ready) {
            unsafe { SDL_ReleaseWindowFromGPUDevice(self.device, self.window) }
        }
    }
    /// Call once the window is back. Gets new pictures.
    pub fn enter(&mut self) -> Result<()> {
        if !self.ready {
            unsafe { claim(self.device, self.window)? }
            self.ready = true;
        }
        Ok(())
    }
    /// The refresh rate of the screen the window is on.
    pub fn refresh(&self) -> f32 {
        unsafe {
            let mode = SDL_GetCurrentDisplayMode(SDL_GetDisplayForWindow(self.window));
            if mode.is_null() { 60. } else { (*mode).refresh_rate }
        }
    }
    unsafe fn shader(&self, code: &[u8], stage: SDL_GPUShaderStage, uses: [u32; 3]) -> Result<*mut SDL_GPUShader> {
        let info = SDL_GPUShaderCreateInfo {
            code_size: code.len(),
            code: code.as_ptr(),
            entrypoint: c"main".as_ptr(),
            format: SDL_GPU_SHADERFORMAT_SPIRV,
            stage,
            num_samplers: uses[0],
            num_storage_buffers: uses[1],
            num_uniform_buffers: uses[2],
            ..Default::default()
        };
        check(unsafe { SDL_CreateGPUShader(self.device, &info) }, "Shader")
    }
    unsafe fn pipeline(
        &self,
        (vertex, uniforms): (&[u8], u32),
        (fragment, samplers, buffers, values): (&[u8], u32, u32, u32),
        shapes: bool,
    ) -> Result<*mut SDL_GPUGraphicsPipeline> {
        unsafe {
            let vertex = self.shader(vertex, SDL_GPU_SHADERSTAGE_VERTEX, [0, 0, uniforms])?;
            let fragment = self.shader(fragment, SDL_GPU_SHADERSTAGE_FRAGMENT, [samplers, buffers, values])?;
            let slot = SDL_GPUVertexBufferDescription {
                slot: 0,
                pitch: size_of::<Shape>() as u32,
                input_rate: SDL_GPU_VERTEXINPUTRATE_INSTANCE,
                instance_step_rate: 0,
            };
            let attributes: Vec<_> = (0..7)
                .map(|i| SDL_GPUVertexAttribute {
                    location: i,
                    buffer_slot: 0,
                    format: if i == 6 {
                        SDL_GPU_VERTEXELEMENTFORMAT_UINT4
                    } else {
                        SDL_GPU_VERTEXELEMENTFORMAT_FLOAT4
                    },
                    offset: i * 16,
                })
                .collect();
            let target = SDL_GPUColorTargetDescription {
                format: self.format,
                blend_state: SDL_GPUColorTargetBlendState {
                    src_color_blendfactor: SDL_GPU_BLENDFACTOR_ONE,
                    dst_color_blendfactor: SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
                    color_blend_op: SDL_GPU_BLENDOP_ADD,
                    src_alpha_blendfactor: SDL_GPU_BLENDFACTOR_ONE,
                    dst_alpha_blendfactor: SDL_GPU_BLENDFACTOR_ONE_MINUS_SRC_ALPHA,
                    alpha_blend_op: SDL_GPU_BLENDOP_ADD,
                    enable_blend: shapes,
                    ..Default::default()
                },
            };
            let mut info = SDL_GPUGraphicsPipelineCreateInfo {
                vertex_shader: vertex,
                fragment_shader: fragment,
                primitive_type: if shapes {
                    SDL_GPU_PRIMITIVETYPE_TRIANGLESTRIP
                } else {
                    SDL_GPU_PRIMITIVETYPE_TRIANGLELIST
                },
                ..Default::default()
            };
            info.target_info.color_target_descriptions = &target;
            info.target_info.num_color_targets = 1;
            if shapes {
                info.vertex_input_state = SDL_GPUVertexInputState {
                    vertex_buffer_descriptions: &slot,
                    num_vertex_buffers: 1,
                    vertex_attributes: attributes.as_ptr(),
                    num_vertex_attributes: attributes.len() as u32,
                };
            }
            let made = check(SDL_CreateGPUGraphicsPipeline(self.device, &info), "Pipeline");
            SDL_ReleaseGPUShader(self.device, vertex);
            SDL_ReleaseGPUShader(self.device, fragment);
            made
        }
    }
    /// Wait until the screen can take the next frame. None while it is hidden.
    pub fn acquire(&mut self) -> Result<Option<Frame>> {
        unsafe {
            let commands = check(SDL_AcquireGPUCommandBuffer(self.device), "Commands")?;
            let (mut texture, mut w, mut h) = (ptr::null_mut(), 0, 0);
            let ok = SDL_WaitAndAcquireGPUSwapchainTexture(commands, self.window, &mut texture, &mut w, &mut h);
            if !ok || texture.is_null() {
                let why = error("Screen");
                SDL_SubmitGPUCommandBuffer(commands);
                return if ok { Ok(None) } else { Err(why) };
            }
            Ok(Some(Frame {
                commands,
                texture,
                w,
                h,
            }))
        }
    }
    pub fn present(&mut self, frame: Frame, canvas: &Canvas, veil: Veil) -> Result<()> {
        unsafe {
            let drawn = self.draw(&frame, canvas, veil);
            ensure!(SDL_SubmitGPUCommandBuffer(frame.commands), error("Submit"));
            drawn
        }
    }
    /// Draw without a screen and read the picture back as RGB.
    pub fn capture(&mut self, canvas: &Canvas, veil: Veil) -> Result<Vec<u8>> {
        let (w, h) = (canvas.size.0 as u32, canvas.size.1 as u32);
        unsafe {
            let texture = self.texture(w, h)?;
            let commands = check(SDL_AcquireGPUCommandBuffer(self.device), "Commands")?;
            let frame = Frame {
                commands,
                texture,
                w,
                h,
            };
            self.draw(&frame, canvas, veil)?;
            let info = SDL_GPUTransferBufferCreateInfo {
                usage: SDL_GPU_TRANSFERBUFFERUSAGE_DOWNLOAD,
                size: w * h * 4,
                ..Default::default()
            };
            let buffer = check(SDL_CreateGPUTransferBuffer(self.device, &info), "Buffer")?;
            let pass = SDL_BeginGPUCopyPass(commands);
            let from = SDL_GPUTextureRegion {
                texture,
                w,
                h,
                d: 1,
                ..Default::default()
            };
            let to = SDL_GPUTextureTransferInfo {
                transfer_buffer: buffer,
                ..Default::default()
            };
            SDL_DownloadFromGPUTexture(pass, &from, &to);
            SDL_EndGPUCopyPass(pass);
            ensure!(SDL_SubmitGPUCommandBuffer(commands), error("Submit"));
            SDL_WaitForGPUIdle(self.device);
            let map = check(SDL_MapGPUTransferBuffer(self.device, buffer, false), "Map")?;
            let raw = std::slice::from_raw_parts(map as *const u8, (w * h * 4) as usize);
            let rgb = raw.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
            SDL_UnmapGPUTransferBuffer(self.device, buffer);
            SDL_ReleaseGPUTransferBuffer(self.device, buffer);
            SDL_ReleaseGPUTexture(self.device, texture);
            Ok(rgb)
        }
    }
    /// Draw into memory and wait until it is done.
    #[cfg(test)]
    pub fn time(&mut self, canvas: &Canvas, veil: Veil) -> Result<()> {
        let (w, h) = (canvas.size.0 as u32, canvas.size.1 as u32);
        unsafe {
            if self.canvas.is_none_or(|(size, _)| size != (w, h)) {
                self.canvas = Some(((w, h), self.texture(w, h)?));
            }
            let texture = self.canvas.unwrap().1;
            let commands = check(SDL_AcquireGPUCommandBuffer(self.device), "Commands")?;
            self.draw(
                &Frame {
                    commands,
                    texture,
                    w,
                    h,
                },
                canvas,
                veil,
            )?;
            SDL_SubmitGPUCommandBuffer(commands);
        }
        self.finish();
        Ok(())
    }
    unsafe fn texture(&self, w: u32, h: u32) -> Result<*mut SDL_GPUTexture> {
        let info = SDL_GPUTextureCreateInfo {
            r#type: SDL_GPU_TEXTURETYPE_2D,
            format: self.format,
            usage: SDL_GPU_TEXTUREUSAGE_COLOR_TARGET | SDL_GPU_TEXTUREUSAGE_SAMPLER,
            width: w.max(1),
            height: h.max(1),
            layer_count_or_depth: 1,
            num_levels: 1,
            ..Default::default()
        };
        check(unsafe { SDL_CreateGPUTexture(self.device, &info) }, "Texture")
    }
    /// Copy `data` to the chip. A growing list only sends what is new.
    unsafe fn send(
        device: *mut SDL_GPUDevice,
        pass: *mut SDL_GPUCopyPass,
        store: &mut Store,
        data: &[u8],
        grows: bool,
    ) -> Result<()> {
        unsafe {
            let need = data.len().max(16) as u32;
            if store.size < need {
                if !store.buffer.is_null() {
                    SDL_ReleaseGPUBuffer(device, store.buffer);
                    SDL_ReleaseGPUTransferBuffer(device, store.transfer);
                }
                let size = need.next_power_of_two().max(1 << 16);
                let info = SDL_GPUBufferCreateInfo {
                    usage: store.usage,
                    size,
                    ..Default::default()
                };
                store.buffer = check(SDL_CreateGPUBuffer(device, &info), "Buffer")?;
                let info = SDL_GPUTransferBufferCreateInfo {
                    usage: SDL_GPU_TRANSFERBUFFERUSAGE_UPLOAD,
                    size,
                    ..Default::default()
                };
                store.transfer = check(SDL_CreateGPUTransferBuffer(device, &info), "Buffer")?;
                (store.size, store.sent) = (size, 0);
            }
            let from = if grows { store.sent } else { 0 };
            if from >= data.len() {
                return Ok(());
            }
            let map = check(SDL_MapGPUTransferBuffer(device, store.transfer, true), "Map")? as *mut u8;
            ptr::copy_nonoverlapping(data[from..].as_ptr(), map, data.len() - from);
            SDL_UnmapGPUTransferBuffer(device, store.transfer);
            let source = SDL_GPUTransferBufferLocation {
                transfer_buffer: store.transfer,
                offset: 0,
            };
            let region = SDL_GPUBufferRegion {
                buffer: store.buffer,
                offset: from as u32,
                size: (data.len() - from) as u32,
            };
            // A frame in flight keeps the old list. Letters are only added.
            SDL_UploadToGPUBuffer(pass, &source, &region, !grows);
            store.sent = data.len();
            Ok(())
        }
    }
    unsafe fn pass(&self, to: &Frame, texture: *mut SDL_GPUTexture, clear: bool) -> *mut SDL_GPURenderPass {
        let [r, g, b] = self.back;
        let target = SDL_GPUColorTargetInfo {
            texture,
            clear_color: SDL_FColor { r, g, b, a: 1. },
            load_op: if clear {
                SDL_GPU_LOADOP_CLEAR
            } else {
                SDL_GPU_LOADOP_DONT_CARE
            },
            store_op: SDL_GPU_STOREOP_STORE,
            ..Default::default()
        };
        unsafe { SDL_BeginGPURenderPass(to.commands, &target, 1, ptr::null()) }
    }
    unsafe fn shapes(&self, frame: &Frame, pass: *mut SDL_GPURenderPass, first: usize, count: usize) {
        if count == 0 {
            return;
        }
        unsafe {
            SDL_BindGPUGraphicsPipeline(pass, self.shapes);
            let size = [frame.w as f32, frame.h as f32, 0., 0.];
            SDL_PushGPUVertexUniformData(frame.commands, 0, size.as_ptr().cast(), 16);
            let list = SDL_GPUBufferBinding {
                buffer: self.list.buffer,
                offset: 0,
            };
            SDL_BindGPUVertexBuffers(pass, 0, &list, 1);
            let read = [self.curves.buffer, self.bands.buffer];
            SDL_BindGPUFragmentStorageBuffers(pass, 0, read.as_ptr(), 2);
            SDL_DrawGPUPrimitives(pass, 4, count as u32, 0, first as u32);
        }
    }
    unsafe fn draw(&mut self, frame: &Frame, canvas: &Canvas, veil: Veil) -> Result<()> {
        unsafe {
            let [menu, front] = &canvas.layers;
            let all = [menu.as_slice(), front].concat();
            let copy = SDL_BeginGPUCopyPass(frame.commands);
            let outlines = &canvas.fonts.outlines;
            let sent = Self::send(self.device, copy, &mut self.list, bytemuck::cast_slice(&all), false)
                .and_then(|_| {
                    let data = bytemuck::cast_slice(&outlines.curves);
                    Self::send(self.device, copy, &mut self.curves, data, true)
                })
                .and_then(|_| {
                    let data = bytemuck::cast_slice(&outlines.bands);
                    Self::send(self.device, copy, &mut self.bands, data, true)
                });
            SDL_EndGPUCopyPass(copy);
            sent?;
            if veil.blur <= 0.001 && veil.dark <= 0.001 {
                let pass = self.pass(frame, frame.texture, true);
                self.shapes(frame, pass, 0, all.len());
                SDL_EndGPURenderPass(pass);
                return Ok(());
            }
            let steps = self.targets(frame.w, frame.h)?;
            let pass = self.pass(frame, steps[0], true);
            self.shapes(frame, pass, 0, menu.len());
            SDL_EndGPURenderPass(pass);
            for (pipeline, from, to) in [
                (self.down, 0, 1),
                (self.down, 1, 2),
                (self.down, 2, 3),
                (self.up, 3, 2),
                (self.up, 2, 1),
            ] {
                let pass = self.pass(frame, steps[to], false);
                self.spread(pass, pipeline, &[steps[from]]);
                SDL_EndGPURenderPass(pass);
            }
            let pass = self.pass(frame, frame.texture, false);
            let amount = [veil.blur, veil.dark, 0., 0.];
            SDL_PushGPUFragmentUniformData(frame.commands, 0, amount.as_ptr().cast(), 16);
            self.spread(pass, self.mix, &[steps[0], steps[1]]);
            self.shapes(frame, pass, menu.len(), front.len());
            SDL_EndGPURenderPass(pass);
            Ok(())
        }
    }
    /// Run a pipeline over the whole target.
    unsafe fn spread(
        &self,
        pass: *mut SDL_GPURenderPass,
        pipeline: *mut SDL_GPUGraphicsPipeline,
        from: &[*mut SDL_GPUTexture],
    ) {
        unsafe {
            SDL_BindGPUGraphicsPipeline(pass, pipeline);
            let images: Vec<_> = from
                .iter()
                .map(|&texture| SDL_GPUTextureSamplerBinding {
                    texture,
                    sampler: self.sampler,
                })
                .collect();
            SDL_BindGPUFragmentSamplers(pass, 0, images.as_ptr(), images.len() as u32);
            SDL_DrawGPUPrimitives(pass, 3, 1, 0, 0);
        }
    }
    unsafe fn targets(&mut self, w: u32, h: u32) -> Result<[*mut SDL_GPUTexture; 4]> {
        if let Some(t) = &self.targets
            && t.size == (w, h)
        {
            return Ok(t.steps);
        }
        self.drop_targets();
        let mut steps = [ptr::null_mut(); 4];
        for (i, step) in steps.iter_mut().enumerate() {
            *step = unsafe { self.texture(w >> i, h >> i)? };
        }
        self.targets = Some(Targets { size: (w, h), steps });
        Ok(steps)
    }
    /// Give back the memory for the blur, for example while a game runs.
    pub fn drop_targets(&mut self) {
        for texture in self.targets.take().into_iter().flat_map(|t| t.steps) {
            unsafe { SDL_ReleaseGPUTexture(self.device, texture) }
        }
    }
    pub fn finish(&self) {
        unsafe {
            SDL_WaitForGPUIdle(self.device);
        }
    }
}
impl Drop for Gpu {
    fn drop(&mut self) {
        self.finish();
        self.drop_targets();
        unsafe {
            for store in [&self.list, &self.curves, &self.bands] {
                SDL_ReleaseGPUBuffer(self.device, store.buffer);
                SDL_ReleaseGPUTransferBuffer(self.device, store.transfer);
            }
            for pipeline in [self.shapes, self.down, self.up, self.mix] {
                SDL_ReleaseGPUGraphicsPipeline(self.device, pipeline);
            }
            SDL_ReleaseGPUSampler(self.device, self.sampler);
            if self.ready {
                SDL_ReleaseWindowFromGPUDevice(self.device, self.window);
            }
            SDL_DestroyGPUDevice(self.device);
        }
    }
}
