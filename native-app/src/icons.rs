//! The lucide icons the app uses, white on transparent so a tint colours them.

use egui::{Color32, Image, Pos2, Rect, Ui, Vec2};

fastframe_icons::icons! {
    /// Every icon the interface draws.
    pub enum Icon {
        prefix: "clutchboard-",
        directory: "../assets/icons-svg/",
        ArrowLeft => "arrow-left",
        Bomb => "bomb",
        Check => "check",
        ChevronDown => "chevron-down",
        ChevronRight => "chevron-right",
        ChevronUp => "chevron-up",
        CircleCheck => "circle-check",
        Circle => "circle",
        Clock => "clock",
        Copy => "copy",
        Crosshair => "crosshair",
        Download => "download",
        Eye => "eye",
        EyeOff => "eye-off",
        Flag => "flag",
        History => "history",
        Info => "info",
        LayoutGrid => "layout-grid",
        Loader => "loader-circle",
        MoreVertical => "ellipsis-vertical",
        OctagonX => "octagon-x",
        Plus => "plus",
        Radio => "radio",
        RefreshCw => "refresh-cw",
        RotateCcw => "rotate-ccw",
        Save => "save",
        ScanSearch => "scan-search",
        Search => "search",
        Send => "send",
        SendHorizontal => "send-horizontal",
        Settings => "settings",
        ShieldCheck => "shield-check",
        Skull => "skull",
        SlidersHorizontal => "sliders-horizontal",
        Star => "star",
        StarFilled => "star-filled",
        Trash => "trash-2",
        TriangleAlert => "triangle-alert",
        Upload => "upload",
        UserRound => "user-round",
        X => "x",
        Mark => "mark",
    }
}

pub fn install(ctx: &egui::Context) {
    egui_extras::install_image_loaders(ctx);
    fastframe_icons::install::<Icon>(ctx);
}

impl Icon {
    /// Paints the icon in a `size` square centred on `center`.
    pub fn paint(self, ui: &Ui, center: Pos2, size: f32, color: Color32) {
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        self.image(color, size).paint_at(ui, egui::emath::GuiRounding::round_to_pixels(rect, ui.pixels_per_point()));
    }

    /// Takes a `size` square in the layout.
    pub fn show(self, ui: &mut Ui, size: f32, color: Color32) -> egui::Response {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
        if ui.is_rect_visible(rect) {
            self.paint(ui, rect.center(), size, color);
        }
        response
    }

    /// A spinning icon (`animate-spin`), for [`Icon::Loader`] and [`Icon::RefreshCw`].
    pub fn paint_spinning(self, ui: &Ui, center: Pos2, size: f32, color: Color32) {
        let turn = (ui.input(|i| i.time) % 1.0) as f32;
        let rect = Rect::from_center_size(center, Vec2::splat(size));
        Image::from_uri(self.uri()).tint(color).fit_to_exact_size(Vec2::splat(size)).rotate(turn * std::f32::consts::TAU, Vec2::splat(0.5)).paint_at(ui, rect);
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
}
