//! A single contour for every popup, its heading, and any controls on its edges.

use gpui::{Bounds, Edges, Pixels, point, px};
use smallvec::SmallVec;

use super::Feather;

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct FeatherClip(SmallVec<[PopupMask; 1]>, f32);

impl FeatherClip {
    /// Interior strips use native opacity rather than rasterizing the entire popup.
    pub(crate) fn opacity(&self) -> f32 {
        1. - self.1
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn combined(&self, other: &Self) -> Self {
        let mut masks = self.clone();
        masks.1 = masks.1.max(other.1);
        masks.0.extend_from_slice(&other.0);
        masks
    }

    /// Sample the most occluding contour once, even where several bands meet.
    pub(crate) fn alpha(&self, x: i32, y: i32, scale: f32) -> f32 {
        let at = point((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
        self.0
            .iter()
            .map(|mask| mask.coverage(at))
            .fold(1., f32::min)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PopupRegion {
    pub bounds: Bounds<Pixels>,
    pub feather: FeatherClip,
}

impl PopupRegion {
    pub fn opaque(bounds: Bounds<Pixels>) -> Self {
        Self {
            bounds,
            feather: FeatherClip::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct PopupMask {
    pub bounds: Bounds<Pixels>,
    cell_width: f32,
    vertical_gaps: [f32; 2],
    // A different underlying grid can require a larger gap. Keep hard limits
    // independent of the initial grid, including edges disabled by the caller.
    vertical_limits: [f32; 2],
    distances: Edges<f32>,
    radius: f32,
    visibility: f32,
}

impl PopupMask {
    pub fn new(bounds: Bounds<Pixels>, cell_width: f32) -> Self {
        Self {
            bounds,
            cell_width,
            vertical_gaps: [cell_width * 0.5; 2],
            vertical_limits: [f32::MAX; 2],
            distances: Edges::default(),
            radius: cell_width * 0.75,
            visibility: 1.,
        }
        .with_feather(Feather::default())
    }

    pub(crate) fn with_radius(mut self, radius: Pixels) -> Self {
        self.radius = f32::from(radius);
        self
    }

    pub(crate) fn motion(mut self, pose: nanobug::animation::transition::Pose) -> Self {
        self.visibility = pose.opacity;
        self
    }

    /// Resolve after including heading ink and edge labels, before applying pane limits.
    /// Suppress floating-point drift at exact row seams, especially at fractional DPI.
    pub(crate) fn align_rows(mut self, origin: Pixels, height: f32) -> Self {
        if height <= 0. {
            return self;
        }
        let gap = |edge: Pixels, direction: f32| {
            let offset = f32::from(edge - origin) * direction;
            let row = offset / height;
            if (offset - row.round() * height).abs() < 0.001 {
                0.
            } else {
                offset - row.floor() * height
            }
        };
        let top = gap(self.bounds.top(), 1.);
        let bottom = gap(self.bounds.bottom(), -1.);
        self.vertical_gaps = [top, bottom];
        self.distances.top = top.min(self.vertical_limits[0]);
        self.distances.bottom = bottom.min(self.vertical_limits[1]);
        self
    }

    pub fn with_feather(mut self, feather: Feather) -> Self {
        let distance = |enabled| if enabled { self.cell_width * 0.5 } else { 0. };
        self.vertical_limits =
            [feather.top, feather.bottom].map(|on| if on { f32::MAX } else { 0. });
        self.distances = Edges {
            top: if feather.top {
                self.vertical_gaps[0]
            } else {
                0.
            },
            right: distance(feather.right),
            bottom: if feather.bottom {
                self.vertical_gaps[1]
            } else {
                0.
            },
            left: distance(feather.left),
        };
        self
    }

    /// Resolve both gaps after including the heading, using the inner edges of the pane strokes.
    pub fn fit_top_right(mut self, pane: Bounds<Pixels>) -> Self {
        self.distances.right = self
            .distances
            .right
            .min(f32::from(pane.right() - self.bounds.right()).max(0.));
        self.limit_top(pane.top())
    }

    /// A lower notification fades only through the gap below its neighbour.
    pub(crate) fn limit_top(mut self, edge: Pixels) -> Self {
        self.limit_vertical(0, self.bounds.top() - edge);
        self
    }

    fn limit_vertical(&mut self, side: usize, gap: Pixels) {
        let limit = f32::from(gap).max(0.);
        self.vertical_limits[side] = self.vertical_limits[side].min(limit);
        self.distances.top = self.distances.top.min(self.vertical_limits[0]);
        self.distances.bottom = self.distances.bottom.min(self.vertical_limits[1]);
    }

    /// Stop at the facing edge of a separate window. A real overlap still uses the
    /// normal stacking order, including popups sharing a border with their host.
    pub(crate) fn avoid(mut self, other: Bounds<Pixels>) -> Self {
        if self.outer().right() <= other.left() || self.outer().left() >= other.right() {
            return self;
        }
        let b = self.bounds;
        let touches = !self.outer().intersect(&other).is_empty();
        let d = &mut self.distances;
        if touches && b.left() >= other.right() {
            d.left = d.left.min(f32::from(b.left() - other.right()));
        } else if touches && b.right() <= other.left() {
            d.right = d.right.min(f32::from(other.left() - b.right()));
        }
        if b.top() >= other.bottom() {
            self.limit_vertical(0, b.top() - other.bottom());
        } else if b.bottom() <= other.top() {
            self.limit_vertical(1, other.top() - b.bottom());
        }
        self
    }

    /// Use the inside of the stroke for a popup within a pane. For a popup
    /// spanning a divider, constrain only the sides still inside that pane.
    pub(crate) fn fit_pane(mut self, grid: Bounds<Pixels>, inside: Bounds<Pixels>) -> Self {
        let b = self.bounds;
        if b.intersect(&grid).is_empty() {
            return self.avoid(grid);
        }
        let d = &mut self.distances;
        if b.left() >= grid.left() {
            d.left = d.left.min(f32::from(b.left() - inside.left()).max(0.));
        }
        if b.right() <= grid.right() {
            d.right = d.right.min(f32::from(inside.right() - b.right()).max(0.));
        }
        if b.top() >= grid.top() {
            self.limit_vertical(0, b.top() - inside.top());
        }
        if b.bottom() <= grid.bottom() {
            self.limit_vertical(1, inside.bottom() - b.bottom());
        }
        self
    }

    pub(crate) fn separate(mut masks: &mut [Self]) {
        while let Some((first, rest)) = masks.split_first_mut() {
            for other in rest.iter_mut() {
                *first = first.avoid(other.bounds);
                *other = other.avoid(first.bounds);
            }
            masks = rest;
        }
    }

    fn outer(&self) -> Bounds<Pixels> {
        let d = self.distances;
        Bounds::from_corners(
            self.bounds.origin - point(px(d.left), px(d.top)),
            self.bounds.bottom_right() + point(px(d.right), px(d.bottom)),
        )
    }

    pub fn include(&mut self, bounds: Bounds<Pixels>) {
        if !bounds.is_empty() {
            self.bounds = self.bounds.union(&bounds);
        }
    }

    /// Hard cut around the heading and outline. Only entrance and exit affect opacity.
    pub(crate) fn coverage(&self, at: gpui::Point<f32>) -> f32 {
        let b = self.bounds;
        let d = self.distances;
        let (dx, horizontal) = if at.x < f32::from(b.center().x) {
            (f32::from(b.left()) - at.x, d.left)
        } else {
            (at.x - f32::from(b.right()), d.right)
        };
        let (dy, vertical) = if at.y < f32::from(b.center().y) {
            (f32::from(b.top()) - at.y, d.top)
        } else {
            (at.y - f32::from(b.bottom()), d.bottom)
        };
        if dx <= 0. && dy <= 0. {
            return 1. - self.visibility;
        }
        // regions() rounds a half-pixel seam up. A sample exactly on that seam
        // belongs to the row above, including the last pixel of a bottom strip.
        if dx >= horizontal || dy > vertical || (dy == vertical && at.y < f32::from(b.top())) {
            return 1.;
        }
        // Keep the arc in the lateral gutter so it never exposes a partial
        // glyph above or below the body, even when a heading spans the width.
        let r = self
            .radius
            .min(horizontal)
            .min(f32::from(b.size.height) * 0.5);
        if vertical > 0. && dx > horizontal - r && dy > vertical - r {
            let x = dx - horizontal + r;
            let y = dy - vertical + r;
            if x * x + y * y >= r * r {
                return 1.;
            }
        }
        1. - self.visibility
    }

    pub(crate) fn visible_parts(
        viewport: Bounds<Pixels>,
        masks: impl IntoIterator<Item = Self>,
        scale: f32,
    ) -> Vec<PopupRegion> {
        masks
            .into_iter()
            .fold(vec![PopupRegion::opaque(viewport)], |visible, mask| {
                visible
                    .into_iter()
                    .flat_map(|part| {
                        mask.regions(part.bounds, scale)
                            .into_iter()
                            .map(move |mut piece| {
                                piece.feather = part.feather.combined(&piece.feather);
                                piece
                            })
                    })
                    .collect()
            })
    }

    /// Only the four narrow strips need pixel processing. Everything beyond them retains
    /// its usual live GPUI paint, regardless of the width of the transition.
    pub fn regions(&self, viewport: Bounds<Pixels>, scale: f32) -> Vec<PopupRegion> {
        if viewport.is_empty() {
            return Vec::new();
        }
        // A logically disjoint neighbour must stay on the normal drawing path
        // even when rounding the band outwards at fractional display scales.
        let outer = self.outer();
        if self.visibility == 0. || outer.intersect(&viewport).is_empty() {
            return vec![PopupRegion::opaque(viewport)];
        }
        let snap = |bounds: Bounds<Pixels>| {
            let pixel = |v: Pixels| px((f32::from(v) * scale).round() / scale);
            Bounds::from_corners(bounds.origin.map(pixel), bounds.bottom_right().map(pixel))
        };
        let outer = snap(outer);
        let band = viewport.intersect(&outer);
        if band.is_empty() {
            return vec![PopupRegion::opaque(viewport)];
        }
        let mut parts: Vec<_> = exposed_regions(viewport, outer)
            .into_iter()
            .filter(|part| !part.is_empty())
            .map(PopupRegion::opaque)
            .collect();
        parts.extend(
            exposed_regions(band, snap(self.bounds))
                .into_iter()
                .filter(|part| !part.is_empty())
                .map(|bounds| PopupRegion {
                    bounds,
                    feather: FeatherClip(smallvec::smallvec![*self], 0.),
                }),
        );
        let inside = band.intersect(&snap(self.bounds));
        if self.visibility < 1. && !inside.is_empty() {
            parts.push(PopupRegion {
                bounds: inside,
                feather: FeatherClip(SmallVec::new(), self.visibility),
            });
        }
        parts
    }
}

/// Split `viewport` into the four strips outside `cutout`, returning empty strips as needed.
pub(crate) fn exposed_regions(
    viewport: Bounds<Pixels>,
    cutout: Bounds<Pixels>,
) -> [Bounds<Pixels>; 4] {
    let hole = viewport.intersect(&cutout);
    if hole.is_empty() {
        return [
            viewport,
            Bounds::default(),
            Bounds::default(),
            Bounds::default(),
        ];
    }
    [
        Bounds::from_corners(viewport.origin, point(viewport.right(), hole.top())),
        Bounds::from_corners(
            point(viewport.left(), hole.top()),
            point(hole.left(), hole.bottom()),
        ),
        Bounds::from_corners(
            point(hole.right(), hole.top()),
            point(viewport.right(), hole.bottom()),
        ),
        Bounds::from_corners(
            point(viewport.left(), hole.bottom()),
            viewport.bottom_right(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds::new(point(px(x), px(y)), gpui::size(px(w), px(h)))
    }

    #[test]
    fn row_alignment_includes_heading_and_preserves_half_columns() {
        for (origin, lh) in [(0., 20.), (3.5, 19.2), (-6., 21.333334)] {
            let y = |row: f32| origin + row * lh;
            let mut mask = PopupMask::new(rect(40., y(3.5), 80., 2. * lh), 10.);
            mask.include(rect(50., y(3.1), 30., 10.));
            let mask = mask
                .align_rows(px(origin), lh)
                .with_feather(Feather::default());
            assert!((mask.outer().top() - px(y(3.))).abs() < px(0.001));
            assert!((mask.outer().bottom() - px(y(6.))).abs() < px(0.001));
            for x in [40., 70., 120.] {
                assert_eq!(mask.coverage(point(x, y(3.) + 0.01)), 0.);
                assert_eq!(mask.coverage(point(x, y(6.) - 0.01)), 0.);
                assert_eq!(mask.coverage(point(x, y(3.) - 0.01)), 1.);
                assert_eq!(mask.coverage(point(x, y(6.) + 0.01)), 1.);
            }
            assert_eq!(mask.coverage(point(35.1, y(4.))), 0.);
            assert_eq!(mask.coverage(point(34.9, y(4.))), 1.);
            assert_eq!(mask.coverage(point(35.1, y(3.) + 0.1)), 1.);
            let aligned =
                PopupMask::new(rect(40., y(3.), 80., 3. * lh), 10.).align_rows(px(origin), lh);
            assert_eq!(aligned.vertical_gaps, [0., 0.]);
        }
    }

    #[test]
    fn one_popup_resolves_each_underlying_grid_from_its_scrolled_origin() {
        let popup = PopupMask::new(rect(30., 61., 125., 60.), 10.).align_rows(px(0.), 16.);
        for (origin, height, top, bottom) in [
            (0., 20., 60., 140.),
            (5., 14., 61., 131.),
            (-4.5, 18.5, 51., 125.),
        ] {
            let aligned = popup.align_rows(px(origin), height);
            assert_eq!(aligned.outer(), rect(25., top, 135., bottom - top));
            assert_eq!(aligned.bounds, popup.bounds);
            for scale in [1., 1.25, 1.5, 2.] {
                let parts = PopupMask::visible_parts(rect(50., 0., 20., 160.), [aligned], scale);
                let visible = |y: i32| {
                    parts.iter().any(|part| {
                        let at = point(px(55.), px((y as f32 + 0.5) / scale));
                        part.bounds.contains(&at)
                            && part.feather.alpha((55. * scale) as i32, y, scale) > 0.
                    })
                };
                let first = (top * scale).round() as i32;
                let end = (bottom * scale).round() as i32;
                assert!(visible(first - 1) && visible(end));
                assert!(!(first..end).any(visible));
            }
        }
    }

    #[test]
    fn realigning_to_larger_rows_keeps_pane_neighbour_and_direction_limits() {
        let popup = PopupMask::new(rect(30., 60., 100., 60.), 10.).align_rows(px(0.), 20.);
        let limited = popup
            .fit_top_right(rect(0., 57., 133., 150.))
            .avoid(rect(30., 123., 90., 15.))
            .align_rows(px(4.), 24.);
        assert_eq!(limited.outer(), rect(25., 57., 108., 66.));
        let hint = popup
            .with_feather(super::super::FeatherSettings::default().hint)
            .align_rows(px(4.), 24.);
        assert_eq!(hint.outer(), rect(25., 52., 105., 68.));
    }

    #[test]
    fn neighbouring_headings_and_borders_stop_both_facing_bands() {
        let center = rect(40., 40., 40., 40.);
        let mut lower = PopupMask::new(rect(50., 96., 20., 20.), 10.);
        lower.include(rect(54., 88., 10., 10.));
        let mut masks = [
            PopupMask::new(center, 10.),
            PopupMask::new(rect(3., 48., 31., 20.), 10.),
            PopupMask::new(rect(86., 50., 25., 20.), 10.),
            PopupMask::new(rect(52., 10., 16., 26.), 10.),
            lower,
        ];
        PopupMask::separate(&mut masks);
        assert_eq!(masks[0].outer(), rect(35., 36., 50., 49.));
        assert_eq!(masks[0].coverage(point(37., 50.)), 0.);
        for mask in &masks[1..] {
            assert!(mask.outer().intersect(&center).is_empty());
        }
        for scale in [1., 1.25, 1.5, 2.] {
            for other in &masks[1..] {
                assert_eq!(
                    masks[0].regions(other.bounds, scale),
                    [PopupRegion::opaque(other.bounds)]
                );
            }
        }
    }

    #[test]
    fn pane_stops_preserve_shared_hint_edges_and_unrelated_directions() {
        let pane = rect(0., 0., 100., 100.);
        let inside = rect(5., 8., 90., 84.);
        let mask = PopupMask::new(rect(7., 13., 85., 70.), 10.);
        assert_eq!(mask.fit_pane(pane, inside).outer(), rect(5., 8., 90., 80.));
        let hint = PopupMask::new(rect(40., 40., 57., 54.), 10.)
            .with_feather(super::super::FeatherSettings::default().hint);
        assert_eq!(hint.fit_pane(pane, inside).outer(), hint.outer());
        let across = PopupMask::new(rect(80., 40., 36., 40.), 9.);
        assert_eq!(
            across.fit_pane(pane, inside).outer(),
            rect(75.5, 35.5, 45., 49.)
        );
        let beside = PopupMask::new(rect(104., 40., 30., 40.), 9.);
        assert_eq!(
            beside.fit_pane(pane, inside).outer(),
            rect(100., 35.5, 38.5, 49.)
        );
        let touching = PopupMask::new(rect(100., 40., 30., 40.), 10.);
        assert_eq!(
            touching.fit_pane(pane, inside).coverage(point(99.9, 60.)),
            1.
        );
    }

    #[test]
    fn toast_remeasures_two_independent_gaps_from_the_title_to_the_pane() {
        let mut body = PopupMask::new(rect(40., 40., 40., 40.), 9.);
        body.include(rect(46., 36., 22., 8.));
        let toast = body.fit_top_right(rect(0., 34., 83., 100.));
        assert_eq!(toast.outer(), rect(35.5, 34., 47.5, 50.5));
        assert_eq!(
            body.fit_top_right(rect(0., 0., 130., 160.)).outer(),
            body.outer()
        );
    }

    #[test]
    fn corner_presets_clip_the_body_and_only_feather_the_selected_edges() {
        let defaults = super::super::FeatherSettings::default();
        let viewport = rect(0., 0., 120., 120.);
        let body = rect(40., 40., 40., 40.);
        for (feather, enabled) in [
            (defaults.popup, [true, true, true, true]),
            (defaults.toast, [true, true, true, true]),
            (defaults.hint, [true, false, false, true]),
        ] {
            let mask = PopupMask::new(body, 8.).with_feather(feather);
            let parts = mask.regions(viewport, 1.5);
            for (p, fade) in [
                point(60., 38.),
                point(82., 60.),
                point(60., 82.),
                point(38., 60.),
            ]
            .into_iter()
            .zip(enabled)
            {
                let region = parts
                    .iter()
                    .find(|r| r.bounds.contains(&p.map(px)))
                    .unwrap();
                assert_eq!(!region.feather.is_empty(), fade);
                if fade {
                    assert!((0.0..0.01).contains(&mask.coverage(p)));
                } else {
                    assert_eq!(mask.coverage(p), 1.);
                }
            }
            assert!(
                !parts
                    .iter()
                    .any(|part| part.bounds.contains(&body.center()))
            );
        }
        let custom = Feather {
            top: false,
            bottom: false,
            left: false,
            right: false,
        };
        let parts = PopupMask::new(body, 8.)
            .with_feather(custom)
            .regions(viewport, 1.5);
        assert!(parts.iter().all(|r| r.feather.is_empty()));
    }

    #[test]
    fn clipped_feather_regions_cover_each_exterior_pixel_once_at_fractional_dpi() {
        let mut mask = PopupMask::new(rect(12., 20., 64., 32.), 8.);
        mask.include(rect(40., 12., 24., 16.));
        for scale in [1., 1.25, 1.5, 2.] {
            for viewport in [rect(0., 0., 96., 72.), rect(9., 6., 48., 51.)] {
                let parts = mask.regions(viewport, scale);
                assert!(parts.len() <= 8);
                for y in 0..(72. * scale) as i32 {
                    for x in 0..(96. * scale) as i32 {
                        let p = point((x as f32 + 0.5) / scale, (y as f32 + 0.5) / scale);
                        let covers = |r: Bounds<Pixels>| {
                            r.left() <= px(p.x)
                                && px(p.x) < r.right()
                                && r.top() <= px(p.y)
                                && px(p.y) < r.bottom()
                        };
                        let mut hits = parts.iter().filter(|part| covers(part.bounds));
                        let alpha = hits
                            .next()
                            .map_or(0., |part| part.feather.alpha(x, y, scale));
                        assert!(hits.next().is_none(), "overlap at {p:?}");
                        let expected = if covers(viewport) {
                            mask.coverage(p)
                        } else {
                            0.
                        };
                        assert!(
                            (alpha - expected).abs() < 0.001,
                            "{p:?}: {alpha} != {expected}"
                        );
                    }
                }
            }
        }
    }
}
