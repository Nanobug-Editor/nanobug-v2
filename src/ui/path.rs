//! Host geometry shared by the plugin scene, grid ink and the Gaussian backdrop.
//! The GPU consumes GPUI paths. CPU coverage and plugin quotas use Lyon triangles,
//! independent of the renderer's private curve representation.
use anyhow::{Result, ensure};
use gpui::{Bounds, Pixels, Point, point, px};
use lyon_algorithms::measure::{PathMeasurements, SampleType};
pub use lyon_path::math::Transform;
use lyon_path::{ArcFlags, Path as Geometry, Polygon, geom::Angle, math, traits::SvgPathBuilder};
use lyon_tessellation::{
    BuffersBuilder, FillTessellator, FillVertex, StrokeTessellator, StrokeVertex, VertexBuffers,
};
pub use lyon_tessellation::{FillOptions, StrokeOptions};

#[derive(Clone, Copy, Debug)]
pub enum PathStyle {
    Stroke(StrokeOptions),
    Fill(FillOptions),
}

#[derive(Clone, Copy, Debug)]
pub struct Vertex {
    pub xy_position: Point<Pixels>,
}

/// A prepared path in logical coordinates. The CPU mesh is also the fallback for
/// SDK strokes with asymmetric end caps or an explicit non-default tolerance.
#[derive(Clone, Debug)]
pub struct Path {
    pub vertices: Vec<Vertex>,
    pub bounds: Bounds<Pixels>,
    source: Option<Geometry>,
    style: PathStyle,
}

impl Path {
    pub fn resource_bytes(&self) -> usize {
        // Each retained Lyon event owns at most three points and one verb.
        let source_bytes = self.source.as_ref().map_or(0, |path| {
            path.iter().count() * (3 * size_of::<math::Point>() + size_of::<u8>())
        });
        size_of::<Self>() + self.vertices.capacity() * size_of::<Vertex>() + source_bytes
    }

    /// Apply the group origin before GPUI builds device-independent curves.
    pub fn to_gpui(&self, offset: Point<Pixels>) -> gpui::Path {
        let mut raw = Geometry::builder();
        let style = if let Some(source) = &self.source {
            raw.extend_from_paths(&[source.as_slice()]);
            match self.style {
                PathStyle::Fill(o) => gpui::PathStyle::Fill(gpui::FillOptions {
                    fill_rule: o.fill_rule,
                }),
                PathStyle::Stroke(o) => gpui::PathStyle::Stroke(gpui::StrokeOptions {
                    line_width: o.line_width,
                    line_cap: o.start_cap,
                    line_join: o.line_join,
                    miter_limit: o.miter_limit,
                }),
            }
        } else {
            // Wind every triangle the same way so shared edges cancel and
            // overlapping caps or joins never punch holes in the stroke.
            for triangle in self.vertices.as_chunks::<3>().0 {
                let [a, mut b, mut c] = triangle.each_ref().map(|v| logical(v.xy_position));
                if (b - a).cross(c - a) < 0. {
                    std::mem::swap(&mut b, &mut c);
                }
                raw.begin(a);
                raw.line_to(b);
                raw.line_to(c);
                raw.end(true);
            }
            gpui::PathStyle::Fill(gpui::FillOptions {
                fill_rule: gpui::FillRule::NonZero,
            })
        };
        let mut builder = gpui::PathBuilder::from(raw).with_style(style);
        builder.translate(offset);
        builder.build().expect("validated finite host path")
    }
}

fn logical(p: Point<Pixels>) -> math::Point {
    math::point(p.x.into(), p.y.into())
}

pub struct PathBuilder {
    raw: lyon_path::builder::WithSvg<lyon_path::BuilderImpl>,
    transform: Option<Transform>,
    pub style: PathStyle,
    dash: Vec<Pixels>,
}

impl PathBuilder {
    pub fn fill() -> Self {
        Self {
            raw: Geometry::svg_builder(),
            transform: None,
            style: PathStyle::Fill(FillOptions::default()),
            dash: Vec::new(),
        }
    }

    pub fn stroke(width: Pixels) -> Self {
        Self::fill().with_style(PathStyle::Stroke(
            StrokeOptions::default().with_line_width(width.into()),
        ))
    }

    pub fn with_style(mut self, style: PathStyle) -> Self {
        self.style = style;
        self
    }

    pub fn dash_array(mut self, dash: &[Pixels]) -> Self {
        self.dash.extend_from_slice(dash);
        self
    }

    pub fn transform(&mut self, transform: Transform) {
        self.transform = Some(transform);
    }

    pub fn move_to(&mut self, to: Point<Pixels>) {
        self.raw.move_to(logical(to));
    }

    pub fn line_to(&mut self, to: Point<Pixels>) {
        self.raw.line_to(logical(to));
    }

    pub fn curve_to(&mut self, to: Point<Pixels>, control: Point<Pixels>) {
        self.raw.quadratic_bezier_to(logical(control), logical(to));
    }

    pub fn cubic_bezier_to(
        &mut self,
        to: Point<Pixels>,
        first: Point<Pixels>,
        second: Point<Pixels>,
    ) {
        self.raw
            .cubic_bezier_to(logical(first), logical(second), logical(to));
    }

    pub fn arc_to(
        &mut self,
        radii: Point<Pixels>,
        rotation: Pixels,
        large_arc: bool,
        sweep: bool,
        to: Point<Pixels>,
    ) {
        self.raw.arc_to(
            logical(radii).to_vector(),
            Angle::degrees(rotation.into()),
            ArcFlags { large_arc, sweep },
            logical(to),
        );
    }

    pub fn add_polygon(&mut self, points: &[Point<Pixels>], closed: bool) {
        let points: Vec<_> = points.iter().copied().map(logical).collect();
        self.raw.add_polygon(Polygon {
            points: &points,
            closed,
        });
    }

    /// Outline spans have individually fitted dash pitches and restart at each title gap.
    pub fn add_dashed_polygon(
        &mut self,
        points: &[Point<Pixels>],
        closed: bool,
        dash: &[Pixels],
    ) -> Result<()> {
        let mut part = Self::fill();
        part.add_polygon(points, closed);
        for event in dashed(&part.raw.build(), dash)?.iter() {
            match event {
                lyon_path::Event::Begin { at } => self.raw.move_to(at),
                lyon_path::Event::Line { to, .. } => self.raw.line_to(to),
                lyon_path::Event::End { .. } => continue,
                _ => unreachable!("polygons only contain straight edges"),
            };
        }
        Ok(())
    }

    pub fn close(&mut self) {
        self.raw.close();
    }

    pub fn build(self) -> Result<Path> {
        let mut shape = self.raw.build();
        if let Some(transform) = self.transform {
            shape = shape.transformed(&transform);
        }
        if !self.dash.is_empty() {
            shape = dashed(&shape, &self.dash)?;
        }
        let mut mesh = VertexBuffers::<math::Point, u16>::new();
        let native = match self.style {
            PathStyle::Fill(options) => {
                FillTessellator::new().tessellate_path(
                    &shape,
                    &options,
                    &mut BuffersBuilder::new(&mut mesh, |v: FillVertex| v.position()),
                )?;
                options.tolerance == FillOptions::DEFAULT_TOLERANCE
            }
            PathStyle::Stroke(options) => {
                StrokeTessellator::new().tessellate_path(
                    &shape,
                    &options,
                    &mut BuffersBuilder::new(&mut mesh, |v: StrokeVertex| v.position()),
                )?;
                options.start_cap == options.end_cap
                    && options.tolerance == StrokeOptions::DEFAULT_TOLERANCE
            }
        };
        let mut vertices = Vec::with_capacity(mesh.indices.len());
        let mut min = mesh.vertices.first().copied().unwrap_or_default();
        let mut max = min;
        for i in mesh.indices {
            let p = mesh.vertices[usize::from(i)];
            ensure!(p.is_finite(), "Non-finite path coordinate");
            min = min.min(p);
            max = max.max(p);
            vertices.push(Vertex {
                xy_position: point(px(p.x), px(p.y)),
            });
        }
        Ok(Path {
            bounds: Bounds::from_corners(point(px(min.x), px(min.y)), point(px(max.x), px(max.y))),
            vertices,
            source: native.then_some(shape),
            style: self.style,
        })
    }
}

/// Resolve dashes once in logical space, before native drawing and CPU rasterization diverge.
fn dashed(shape: &Geometry, pattern: &[Pixels]) -> Result<Geometry> {
    ensure!(
        !pattern.is_empty()
            && pattern
                .iter()
                .all(|&p| f32::from(p).is_finite() && p > px(0.)),
        "Dash lengths must be finite and positive"
    );
    let measures = PathMeasurements::from_path(shape, 0.01);
    let mut sampler = measures.create_sampler(shape, SampleType::Normalized);
    let length = sampler.length();
    let mut output = Geometry::builder();
    let mut position = 0.;
    for (index, step) in pattern.iter().cycle().enumerate() {
        if position >= length {
            break;
        }
        let next = (position + f32::from(*step)).min(length);
        ensure!(
            next > position && index < 96_000,
            "Invalid or excessive path dash pattern"
        );
        if index % 2 == 0 {
            sampler.split_range(position / length..next / length, &mut output);
        }
        position = next;
    }
    Ok(output.build())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fitted_outline_dashes_restart_across_title_gaps() -> Result<()> {
        let mut path = PathBuilder::stroke(px(2.));
        for x in [0., 20.] {
            path.add_dashed_polygon(
                &[point(px(x), px(4.)), point(px(x + 8.), px(4.))],
                false,
                &[px(3.), px(2.)],
            )?;
        }
        let path = path.build()?;
        let spans: Vec<_> = path
            .source
            .as_ref()
            .unwrap()
            .iter()
            .filter_map(|event| match event {
                lyon_path::Event::Line { from, to } => Some((from.x, to.x)),
                _ => None,
            })
            .collect();
        assert_eq!(spans, [(0., 3.), (5., 8.), (20., 23.), (25., 28.)]);
        assert_eq!(path.bounds.left(), px(0.));
        assert_eq!(path.bounds.right(), px(28.));
        Ok(())
    }

    #[test]
    fn invalid_dash_lengths_are_rejected_before_sampling() {
        for step in [0., -1., f32::INFINITY, f32::NAN] {
            let mut path = PathBuilder::stroke(px(1.)).dash_array(&[px(1.), px(step)]);
            path.move_to(point(px(0.), px(0.)));
            path.line_to(point(px(40.), px(0.)));
            assert!(path.build().is_err());
        }
    }

    #[test]
    fn asymmetric_caps_retain_the_mesh_and_transformed_extent() -> Result<()> {
        use lyon_tessellation::LineCap;
        let mut path = PathBuilder::stroke(px(4.)).with_style(PathStyle::Stroke(
            StrokeOptions::default()
                .with_line_width(4.)
                .with_end_cap(LineCap::Square),
        ));
        path.move_to(point(px(0.), px(0.)));
        path.line_to(point(px(10.), px(0.)));
        path.transform(Transform::translation(7., 8.));
        let path = path.build()?;
        assert!(path.source.is_none());
        assert_eq!(path.bounds.left(), px(7.));
        assert_eq!(path.bounds.right(), px(19.));
        assert_eq!(path.bounds.top(), px(6.));
        assert_eq!(path.bounds.bottom(), px(10.));
        let _ = path.to_gpui(point(px(20.), px(40.)));
        Ok(())
    }
}
