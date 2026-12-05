//! Bounded, self-contained vector artwork for native tree rows.
use std::collections::BTreeMap;

/// Validate named `icons` without filesystem access, accepting only simple vector shapes.
pub(super) fn validate(icons: &BTreeMap<String, String>) -> Result<usize, String> {
    if icons.len() > 32 {
        return Err("At most 32 native SVG icons are allowed".into());
    }
    let mut bytes = 0;
    for (key, svg) in icons {
        if key.is_empty() || key.len() > 64 || svg.len() > 4096 {
            return Err("SVG icon keys need 1–64 bytes and artwork at most 4096 bytes".into());
        }
        let doc = roxmltree::Document::parse(svg).map_err(|_| "Invalid SVG icon XML")?;
        if doc.root_element().tag_name().name() != "svg" || doc.descendants().count() > 128 {
            return Err("SVG icons require a bounded SVG root".into());
        }
        for node in doc.descendants().filter(|node| node.is_element()) {
            if node.tag_name().namespace() != Some("http://www.w3.org/2000/svg")
                || !matches!(
                    node.tag_name().name(),
                    "svg"
                        | "g"
                        | "path"
                        | "circle"
                        | "ellipse"
                        | "rect"
                        | "line"
                        | "polyline"
                        | "polygon"
                )
            {
                return Err("SVG icons support self-contained vector shapes only".into());
            }
            for attribute in node.attributes() {
                if attribute.namespace().is_some()
                    || !matches!(
                        attribute.name(),
                        "viewBox"
                            | "width"
                            | "height"
                            | "fill"
                            | "stroke"
                            | "stroke-width"
                            | "stroke-linecap"
                            | "stroke-linejoin"
                            | "d"
                            | "cx"
                            | "cy"
                            | "r"
                            | "x"
                            | "y"
                            | "x1"
                            | "x2"
                            | "y1"
                            | "y2"
                            | "rx"
                            | "ry"
                            | "points"
                            | "opacity"
                            | "fill-opacity"
                            | "stroke-opacity"
                            | "transform"
                            | "color"
                            | "fill-rule"
                            | "clip-rule"
                            | "stroke-dasharray"
                            | "stroke-dashoffset"
                    )
                    || attribute.value().to_ascii_lowercase().contains("url(")
                {
                    return Err("SVG icons cannot reference external resources or styles".into());
                }
            }
        }
        bytes += key.len() + svg.len();
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// External images, links, styles, malformed input and oversized payloads never reach rendering.
    #[test]
    fn plugin_svg_icons_are_bounded_vectors() {
        let check = |svg: &str| validate(&BTreeMap::from([("tag".into(), svg.into())]));
        assert!(check(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M0 0L8 8" stroke="#ffcc00"/></svg>"##).is_ok());
        for body in [
            "<image href='file:///secret'/>",
            "<use href='https://example.com/a.svg'/>",
            "<script/>",
            "<path fill='url(#x)'/>",
            "<path style='fill:red'/>",
        ] {
            assert!(
                check(&format!(
                    "<svg xmlns='http://www.w3.org/2000/svg'>{body}</svg>"
                ))
                .is_err()
            );
        }
        assert!(check("<svg").is_err());
        assert!(check(&" ".repeat(4097)).is_err());
    }
}
