pub(super) fn icon_paintable(name: &str, size: i32) -> Option<gtk::IconPaintable> {
    let display = gtk::gdk::Display::default()?;
    let theme = gtk::IconTheme::for_display(&display);
    Some(theme.lookup_icon(
        name,
        &[],
        size,
        1,
        gtk::TextDirection::None,
        gtk::IconLookupFlags::empty(),
    ))
}

pub(super) fn icon_for_kind(kind: &str) -> &'static str {
    match kind {
        "image" => "image-x-generic-symbolic",
        "video" => "video-x-generic-symbolic",
        "audio" => "audio-x-generic-symbolic",
        "pdf" | "doc" => "x-office-document-symbolic",
        _ => "text-x-generic-symbolic",
    }
}

pub(super) fn kind_title(kind: &str, extension: &str) -> &'static str {
    let ext = extension.to_ascii_lowercase();
    match ext.as_str() {
        "uproject" | "unity" => "Game Project",
        "pak" | "pck" | "assetbundle" => "Game Package",
        "uasset" | "prefab" | "tscn" | "gd" => "Game Asset",
        "sav" | "save" | "ess" | "fos" => "Game Save",
        _ if kind == "model" => "3D Model",
        _ if kind == "pdf" => "PDF",
        _ => match kind {
            "image" => "Image",
            "video" => "Video",
            "audio" => "Audio",
            "doc" => "Document",
            _ => "Other",
        },
    }
}

pub(super) fn kind_label(kind: &str, extension: &str) -> String {
    let title = kind_title(kind, extension);
    if extension.is_empty() || extension.eq_ignore_ascii_case(kind) {
        title.to_owned()
    } else {
        format!("{title} · {}", extension.to_ascii_uppercase())
    }
}

pub(super) fn fmt_date(secs: Option<f64>) -> Option<String> {
    secs.and_then(fileid_engine::util::display::fmt_local_day)
}

pub(super) fn glass_card() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .css_classes(["glass-card"])
        .build()
}

const MAX_DECODE_PX: i32 = 4096;
const MAX_SCALE: i32 = 4;

/// Decode size for `dim` logical pixels on a display at `scale`: sharp on
/// HiDPI, never past `MAX_DECODE_PX` (and never below `dim`).
pub(super) fn hidpi_px(dim: i32, scale: i32) -> i32 {
    dim.saturating_mul(scale.clamp(1, MAX_SCALE))
        .min(MAX_DECODE_PX)
        .max(dim)
}

/// `hidpi_px` at the scale of the widget the image will be drawn in.
pub(super) fn decode_px(widget: &impl gtk::prelude::IsA<gtk::Widget>, dim: i32) -> i32 {
    use gtk::prelude::WidgetExt;
    hidpi_px(dim, widget.scale_factor())
}

#[cfg(test)]
mod tests {
    use super::{hidpi_px, kind_label, kind_title};

    #[test]
    fn catalog_kind_labels_include_3d_and_game_types() {
        assert_eq!(kind_label("model", "blend"), "3D Model · BLEND");
        assert_eq!(kind_label("other", "uproject"), "Game Project · UPROJECT");
        assert_eq!(kind_label("other", "pak"), "Game Package · PAK");
        assert_eq!(kind_label("other", "sav"), "Game Save · SAV");
        assert_eq!(kind_label("pdf", "pdf"), "PDF");
        assert_eq!(kind_title("other", "uasset"), "Game Asset");
        assert_eq!(kind_title("model", "stl"), "3D Model");
    }

    #[test]
    fn decode_sizes_follow_the_display_scale_within_a_cap() {
        assert_eq!(hidpi_px(256, 1), 256);
        assert_eq!(hidpi_px(256, 2), 512);
        assert_eq!(hidpi_px(256, 3), 768);
        assert_eq!(hidpi_px(256, 0), 256);
        assert_eq!(hidpi_px(256, 9), 1024);
        assert_eq!(hidpi_px(2400, 2), 4096);
        assert_eq!(hidpi_px(1200, 2), 2400);
        assert_eq!(hidpi_px(5000, 2), 5000);
    }
}
