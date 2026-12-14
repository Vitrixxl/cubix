//! The ground and the surfaces over it. The ground (scene.wgsl) is drawn by one small wgpu pipeline straight into the
//! frame; the surfaces (the panels, the bars, the drawers, menus and dialogs) are plain: their colour, a hairline, a
//! short shadow. `Surface` is a container drawing its pane, then its content.
use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer, renderer::Renderer as _};
use iced::widget::shader::Viewport;
use iced::{Background, Border, Color, Element, Event, Length, Padding, Rectangle, Shadow, Size, Vector, wgpu};
use iced_wgpu::primitive::{self, Renderer as _};

use crate::theme::{fade, is_dark, shade};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct Scene {
    /// Target width, height (physical px), whether it is in linear colour, unused.
    res: [f32; 4],
    /// The ground and its three fields of colour, from the theme (sRGB).
    colours: [[f32; 4]; 4],
}

pub struct Pipeline {
    pipeline: wgpu::RenderPipeline,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    linear: bool,
}

impl primitive::Pipeline for Pipeline {
    fn new(device: &wgpu::Device, _queue: &wgpu::Queue, format: wgpu::TextureFormat) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("qbix ground"), source: wgpu::ShaderSource::Wgsl(include_str!("scene.wgsl").into()) });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("qbix ground"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(std::mem::size_of::<Scene>() as u64) },
                count: None,
            }],
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor { label: Some("qbix ground"), size: std::mem::size_of::<Scene>() as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor { label: Some("qbix ground"), layout: &layout, entries: &[wgpu::BindGroupEntry { binding: 0, resource: uniform.as_entire_binding() }] });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("qbix ground"), bind_group_layouts: &[&layout], push_constant_ranges: &[] });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("qbix ground"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), buffers: &[], compilation_options: Default::default() },
            fragment: Some(wgpu::FragmentState { module: &module, entry_point: Some("fs"), targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })], compilation_options: Default::default() }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        });
        Self { pipeline, uniform, group, linear: format.is_srgb() }
    }
}

#[derive(Debug)]
struct Ground;

impl primitive::Primitive for Ground {
    type Pipeline = Pipeline;

    fn prepare(&self, pipeline: &mut Pipeline, _device: &wgpu::Device, queue: &wgpu::Queue, _bounds: &Rectangle, viewport: &Viewport) {
        let size = viewport.physical_size();
        let colours = crate::theme::ground().map(|c| [c.r, c.g, c.b, 1.0]);
        let scene = Scene { res: [size.width as f32, size.height as f32, if pipeline.linear { 1.0 } else { 0.0 }, 0.0], colours };
        queue.write_buffer(&pipeline.uniform, 0, bytemuck::bytes_of(&scene));
    }

    fn draw(&self, pipeline: &Pipeline, pass: &mut wgpu::RenderPass<'_>) -> bool {
        pass.set_pipeline(&pipeline.pipeline);
        pass.set_bind_group(0, &pipeline.group, &[]);
        pass.draw(0..3, 0..1);
        true
    }
}

/// The window's ground, behind everything.
pub struct Backdrop;

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Backdrop {
    fn size(&self) -> Size<Length> { Size::new(Length::Fill, Length::Fill) }

    fn layout(&mut self, _tree: &mut Tree, _renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node { layout::atomic(limits, Length::Fill, Length::Fill) }

    fn draw(&self, _tree: &Tree, renderer: &mut iced::Renderer, _theme: &iced::Theme, _style: &renderer::Style, layout: Layout<'_>, _cursor: mouse::Cursor, _viewport: &Rectangle) {
        renderer.draw_primitive(layout.bounds(), Ground);
    }
}

impl<'a, Message: 'a> From<Backdrop> for Element<'a, Message> {
    fn from(b: Backdrop) -> Self { Element::new(b) }
}

/// How a surface looks: its colour, its corners, and how high it floats (its shadow's strength and blur).
#[derive(Clone, Copy, Debug)]
pub struct Material {
    pub fill: Color,
    pub radius: f32,
    pub shadow: f32,
    pub blur: f32,
}

/// Draws a surface of `material` at `bounds`, faded by `opacity`: its fill, a hairline around it, its shadow under it.
pub fn draw_surface(renderer: &mut iced::Renderer, material: &Material, bounds: Rectangle, opacity: f32) {
    let (edge, shadow) = (crate::theme::glass_edge(), material.shadow * if is_dark() { 1.5 } else { 0.4 });
    renderer.fill_quad(
        renderer::Quad {
            bounds,
            border: Border { radius: material.radius.min(bounds.height / 2.0).into(), width: if edge.a > 0.0 { 1.0 } else { 0.0 }, color: fade(edge, opacity) },
            shadow: Shadow { color: fade(shade(), shadow.min(0.5) * opacity), offset: Vector::new(0.0, (material.blur * 0.25).max(1.0)), blur_radius: material.blur },
            snap: true,
        },
        Background::Color(fade(material.fill, opacity)),
    );
}

/// A container on a surface: its pane, then its content.
pub struct Surface<'a, Message> {
    content: Element<'a, Message>,
    material: Material,
    padding: Padding,
    width: Length,
    height: Length,
    opacity: f32,
}

pub fn surface<'a, Message>(material: Material, content: impl Into<Element<'a, Message>>) -> Surface<'a, Message> {
    Surface { content: content.into(), material, padding: Padding::ZERO, width: Length::Shrink, height: Length::Shrink, opacity: 1.0 }
}

impl<'a, Message> Surface<'a, Message> {
    pub fn padding(mut self, p: impl Into<Padding>) -> Self {
        self.padding = p.into();
        self
    }
    pub fn width(mut self, w: impl Into<Length>) -> Self {
        self.width = w.into();
        self
    }
    pub fn height(mut self, h: impl Into<Length>) -> Self {
        self.height = h.into();
        self
    }
    /// Fades the pane (its content fades by its own colours).
    pub fn opacity(mut self, o: f32) -> Self {
        self.opacity = o;
        self
    }
}

impl<'a, Message> Widget<Message, iced::Theme, iced::Renderer> for Surface<'a, Message> {
    fn size(&self) -> Size<Length> { Size::new(self.width, self.height) }
    fn children(&self) -> Vec<Tree> { vec![Tree::new(&self.content)] }
    fn diff(&self, tree: &mut Tree) { tree.diff_children(std::slice::from_ref(&self.content)) }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::padded(limits, self.width, self.height, self.padding, |l| self.content.as_widget_mut().layout(&mut tree.children[0], renderer, l))
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout.children().next().unwrap(), renderer, operation)
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &iced::Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout.children().next().unwrap(), cursor, renderer, clipboard, shell, viewport)
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &iced::Renderer) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(&tree.children[0], layout.children().next().unwrap(), cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut iced::Renderer, theme: &iced::Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        if self.opacity <= 0.001 { return }
        draw_surface(renderer, &self.material, layout.bounds(), self.opacity);
        self.content.as_widget().draw(&tree.children[0], renderer, theme, style, layout.children().next().unwrap(), cursor, viewport);
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &iced::Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.children().next().unwrap(), renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<Surface<'a, Message>> for Element<'a, Message> {
    fn from(s: Surface<'a, Message>) -> Self { Element::new(s) }
}

/// A page on its way in or out: its content drawn moved by `by` (a share of its own size each way), cut at its
/// frame (a margin's width further at the sides). Only a `live` one takes what is pressed.
pub struct Slide<'a, Message> {
    content: Element<'a, Message>,
    by: Vector,
    live: bool,
}

pub fn slide<'a, Message>(content: impl Into<Element<'a, Message>>, by: Vector, live: bool) -> Slide<'a, Message> { Slide { content: content.into(), by, live } }

impl<'a, Message> Widget<Message, iced::Theme, iced::Renderer> for Slide<'a, Message> {
    fn size(&self) -> Size<Length> { Size::new(Length::Fill, Length::Fill) }
    fn children(&self) -> Vec<Tree> { vec![Tree::new(&self.content)] }
    fn diff(&self, tree: &mut Tree) { tree.diff_children(std::slice::from_ref(&self.content)) }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        layout::padded(limits, Length::Fill, Length::Fill, Padding::ZERO, |l| self.content.as_widget_mut().layout(&mut tree.children[0], renderer, l))
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        self.content.as_widget_mut().operate(&mut tree.children[0], layout.children().next().unwrap(), renderer, operation)
    }

    fn update(&mut self, tree: &mut Tree, event: &Event, layout: Layout<'_>, cursor: mouse::Cursor, renderer: &iced::Renderer, clipboard: &mut dyn Clipboard, shell: &mut Shell<'_, Message>, viewport: &Rectangle) {
        if !self.live && !matches!(event, Event::Window(_)) { return }
        self.content.as_widget_mut().update(&mut tree.children[0], event, layout.children().next().unwrap(), cursor, renderer, clipboard, shell, viewport)
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &iced::Renderer) -> mouse::Interaction {
        if !self.live { return mouse::Interaction::None }
        self.content.as_widget().mouse_interaction(&tree.children[0], layout.children().next().unwrap(), cursor, viewport, renderer)
    }

    fn draw(&self, tree: &Tree, renderer: &mut iced::Renderer, theme: &iced::Theme, style: &renderer::Style, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle) {
        let b = layout.bounds();
        let by = Vector::new((self.by.x * (b.width + 80.0)).round(), (self.by.y * b.height).round());
        if by.x.abs() >= b.width + 80.0 || by.y.abs() >= b.height { return }
        let child = layout.children().next().unwrap();
        if by == Vector::ZERO { return self.content.as_widget().draw(&tree.children[0], renderer, theme, style, child, cursor, viewport) }
        // What the content may draw in is told to it too, moved back with it: a layer it opens itself (a button's)
        // would otherwise show outside the frame.
        let clip = Rectangle { x: b.x - 40.0, width: b.width + 80.0, ..b };
        let Some(seen) = (clip - by).intersection(&(*viewport - by)) else { return };
        renderer.with_layer(clip, |r| r.with_translation(by, |r| self.content.as_widget().draw(&tree.children[0], r, theme, style, child, mouse::Cursor::Unavailable, &seen)));
    }

    fn overlay<'b>(&'b mut self, tree: &'b mut Tree, layout: Layout<'b>, renderer: &iced::Renderer, viewport: &Rectangle, translation: Vector) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        if !self.live { return None }
        self.content.as_widget_mut().overlay(&mut tree.children[0], layout.children().next().unwrap(), renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<Slide<'a, Message>> for Element<'a, Message> {
    fn from(s: Slide<'a, Message>) -> Self { Element::new(s) }
}
