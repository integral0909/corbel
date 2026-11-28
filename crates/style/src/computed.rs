//! Computed value types and the [`ComputedStyle`] struct.

use corbel_css::tokenizer::fmt_num;
use corbel_css::Color;

/// A length that may still depend on a percentage base.
/// The used value is `px + base * pct / 100`.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Lp {
    pub px: f32,
    pub pct: f32,
}

impl Lp {
    pub const ZERO: Lp = Lp { px: 0.0, pct: 0.0 };

    pub fn px(v: f32) -> Lp {
        Lp { px: v, pct: 0.0 }
    }

    pub fn pct(v: f32) -> Lp {
        Lp { px: 0.0, pct: v }
    }

    /// Resolves against a percentage base.
    pub fn resolve(self, base: f32) -> f32 {
        self.px + base * self.pct / 100.0
    }

    /// Resolves, treating percentages as zero when the base is unknown.
    pub fn resolve_opt(self, base: Option<f32>) -> f32 {
        match base {
            Some(b) => self.resolve(b),
            None => self.px,
        }
    }

    pub fn has_pct(self) -> bool {
        self.pct != 0.0
    }

    pub fn to_css(self) -> String {
        match (self.px != 0.0, self.pct != 0.0) {
            (_, false) => format!("{}px", fmt_num(self.px)),
            (false, true) => format!("{}%", fmt_num(self.pct)),
            (true, true) => format!("calc({}% + {}px)", fmt_num(self.pct), fmt_num(self.px)),
        }
    }
}

/// `auto` or a length-percentage.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Size {
    #[default]
    Auto,
    Lp(Lp),
}

impl Size {
    pub fn is_auto(self) -> bool {
        matches!(self, Size::Auto)
    }

    /// Resolves against a base; `auto` gives `None`.
    pub fn resolve(self, base: f32) -> Option<f32> {
        match self {
            Size::Auto => None,
            Size::Lp(l) => Some(l.resolve(base)),
        }
    }

    /// Resolves when the base may be unknown. A percentage against an
    /// unknown base behaves as `auto`.
    pub fn resolve_opt(self, base: Option<f32>) -> Option<f32> {
        match (self, base) {
            (Size::Auto, _) => None,
            (Size::Lp(l), Some(b)) => Some(l.resolve(b)),
            (Size::Lp(l), None) if !l.has_pct() => Some(l.px),
            _ => None,
        }
    }

    pub fn to_css(self) -> String {
        match self {
            Size::Auto => "auto".into(),
            Size::Lp(l) => l.to_css(),
        }
    }
}

macro_rules! keyword_enum {
    ($(#[$m:meta])* $name:ident { $($variant:ident => $css:literal),+ $(,)? }) => {
        $(#[$m])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant),+ }

        impl $name {
            /// Parses the CSS keyword (ASCII case-insensitive).
            pub fn from_css(s: &str) -> Option<Self> {
                let lower = s.to_ascii_lowercase();
                match lower.as_str() {
                    $($css => Some($name::$variant),)+
                    _ => None,
                }
            }

            /// The CSS keyword.
            pub fn to_css(self) -> &'static str {
                match self { $($name::$variant => $css),+ }
            }
        }
    };
}

keyword_enum!(Display {
    None => "none",
    Block => "block",
    Inline => "inline",
    InlineBlock => "inline-block",
    Flex => "flex",
    InlineFlex => "inline-flex",
    ListItem => "list-item",
    Table => "table",
    InlineTable => "inline-table",
    TableRowGroup => "table-row-group",
    TableHeaderGroup => "table-header-group",
    TableFooterGroup => "table-footer-group",
    TableRow => "table-row",
    TableCell => "table-cell",
    TableCaption => "table-caption",
    TableColumn => "table-column",
    TableColumnGroup => "table-column-group",
    Contents => "contents",
    FlowRoot => "flow-root",
});

impl Display {
    /// Whether this display value puts the box on the inline level.
    pub fn is_inline_level(self) -> bool {
        matches!(
            self,
            Display::Inline | Display::InlineBlock | Display::InlineFlex | Display::InlineTable
        )
    }

    /// The block-level equivalent used for floats, absolutes and flex items.
    pub fn blockify(self) -> Display {
        match self {
            Display::Inline | Display::InlineBlock => Display::Block,
            Display::InlineFlex => Display::Flex,
            Display::InlineTable => Display::Table,
            Display::TableRowGroup
            | Display::TableHeaderGroup
            | Display::TableFooterGroup
            | Display::TableRow
            | Display::TableCell
            | Display::TableCaption
            | Display::TableColumn
            | Display::TableColumnGroup => Display::Block,
            d => d,
        }
    }
}

keyword_enum!(Position {
    Static => "static",
    Relative => "relative",
    Absolute => "absolute",
    Fixed => "fixed",
    Sticky => "sticky",
});

impl Position {
    pub fn is_positioned(self) -> bool {
        self != Position::Static
    }
    pub fn is_out_of_flow(self) -> bool {
        matches!(self, Position::Absolute | Position::Fixed)
    }
}

keyword_enum!(Float { None => "none", Left => "left", Right => "right" });
keyword_enum!(Clear { None => "none", Left => "left", Right => "right", Both => "both" });
keyword_enum!(BoxSizing { ContentBox => "content-box", BorderBox => "border-box" });
keyword_enum!(BorderStyle {
    None => "none",
    Hidden => "hidden",
    Solid => "solid",
    Dashed => "dashed",
    Dotted => "dotted",
    Double => "double",
    Groove => "groove",
    Ridge => "ridge",
    Inset => "inset",
    Outset => "outset",
});

impl BorderStyle {
    pub fn is_visible(self) -> bool {
        !matches!(self, BorderStyle::None | BorderStyle::Hidden)
    }
}

keyword_enum!(FontStyle { Normal => "normal", Italic => "italic", Oblique => "oblique" });
keyword_enum!(TextAlign {
    Left => "left",
    Right => "right",
    Center => "center",
    Justify => "justify",
    Start => "start",
    End => "end",
});
keyword_enum!(TextTransform {
    None => "none",
    Uppercase => "uppercase",
    Lowercase => "lowercase",
    Capitalize => "capitalize",
});
keyword_enum!(WhiteSpace {
    Normal => "normal",
    Nowrap => "nowrap",
    Pre => "pre",
    PreWrap => "pre-wrap",
    PreLine => "pre-line",
    BreakSpaces => "break-spaces",
});

impl WhiteSpace {
    /// Whether runs of spaces and tabs collapse.
    pub fn collapses_spaces(self) -> bool {
        matches!(
            self,
            WhiteSpace::Normal | WhiteSpace::Nowrap | WhiteSpace::PreLine
        )
    }
    /// Whether newlines are kept as forced breaks.
    pub fn keeps_newlines(self) -> bool {
        !matches!(self, WhiteSpace::Normal | WhiteSpace::Nowrap)
    }
    /// Whether lines may wrap.
    pub fn wraps(self) -> bool {
        !matches!(self, WhiteSpace::Nowrap | WhiteSpace::Pre)
    }
}

keyword_enum!(ListStyleType {
    None => "none",
    Disc => "disc",
    Circle => "circle",
    Square => "square",
    Decimal => "decimal",
    DecimalLeadingZero => "decimal-leading-zero",
    LowerAlpha => "lower-alpha",
    UpperAlpha => "upper-alpha",
    LowerLatin => "lower-latin",
    UpperLatin => "upper-latin",
    LowerRoman => "lower-roman",
    UpperRoman => "upper-roman",
});
keyword_enum!(ListStylePosition { Outside => "outside", Inside => "inside" });
keyword_enum!(Overflow {
    Visible => "visible",
    Hidden => "hidden",
    Clip => "clip",
    Scroll => "scroll",
    Auto => "auto",
});

impl Overflow {
    pub fn clips(self) -> bool {
        self != Overflow::Visible
    }
}

keyword_enum!(Visibility { Visible => "visible", Hidden => "hidden", Collapse => "collapse" });
keyword_enum!(FlexDirection {
    Row => "row",
    RowReverse => "row-reverse",
    Column => "column",
    ColumnReverse => "column-reverse",
});

impl FlexDirection {
    pub fn is_row(self) -> bool {
        matches!(self, FlexDirection::Row | FlexDirection::RowReverse)
    }
    pub fn is_reverse(self) -> bool {
        matches!(
            self,
            FlexDirection::RowReverse | FlexDirection::ColumnReverse
        )
    }
}

keyword_enum!(FlexWrap { Nowrap => "nowrap", Wrap => "wrap", WrapReverse => "wrap-reverse" });
keyword_enum!(JustifyContent {
    FlexStart => "flex-start",
    FlexEnd => "flex-end",
    Center => "center",
    SpaceBetween => "space-between",
    SpaceAround => "space-around",
    SpaceEvenly => "space-evenly",
    Start => "start",
    End => "end",
    Left => "left",
    Right => "right",
    Normal => "normal",
    Stretch => "stretch",
});
keyword_enum!(AlignItems {
    Stretch => "stretch",
    FlexStart => "flex-start",
    FlexEnd => "flex-end",
    Center => "center",
    Baseline => "baseline",
    Start => "start",
    End => "end",
    Normal => "normal",
    SelfStart => "self-start",
    SelfEnd => "self-end",
});
keyword_enum!(AlignSelf {
    Auto => "auto",
    Stretch => "stretch",
    FlexStart => "flex-start",
    FlexEnd => "flex-end",
    Center => "center",
    Baseline => "baseline",
    Start => "start",
    End => "end",
    Normal => "normal",
    SelfStart => "self-start",
    SelfEnd => "self-end",
});
keyword_enum!(AlignContent {
    Stretch => "stretch",
    FlexStart => "flex-start",
    FlexEnd => "flex-end",
    Center => "center",
    SpaceBetween => "space-between",
    SpaceAround => "space-around",
    SpaceEvenly => "space-evenly",
    Start => "start",
    End => "end",
    Normal => "normal",
});
keyword_enum!(BackgroundRepeat {
    Repeat => "repeat",
    RepeatX => "repeat-x",
    RepeatY => "repeat-y",
    NoRepeat => "no-repeat",
    Space => "space",
    Round => "round",
});
keyword_enum!(TextOverflow { Clip => "clip", Ellipsis => "ellipsis" });
keyword_enum!(ObjectFit {
    Fill => "fill",
    Contain => "contain",
    Cover => "cover",
    None => "none",
    ScaleDown => "scale-down",
});
keyword_enum!(BorderCollapse { Separate => "separate", Collapse => "collapse" });

/// `line-height`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum LineHeight {
    Normal,
    Number(f32),
    Px(f32),
}

impl LineHeight {
    /// The used line height for a font size.
    pub fn resolve(self, font_size: f32) -> f32 {
        match self {
            LineHeight::Normal => font_size * 1.2,
            LineHeight::Number(n) => font_size * n,
            LineHeight::Px(p) => p,
        }
    }
}

/// `vertical-align`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VerticalAlign {
    Baseline,
    Sub,
    Super,
    TextTop,
    TextBottom,
    Middle,
    Top,
    Bottom,
    Length(f32),
}

/// Text decoration lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct TextDecoration {
    pub underline: bool,
    pub overline: bool,
    pub line_through: bool,
}

impl TextDecoration {
    pub fn any(self) -> bool {
        self.underline || self.overline || self.line_through
    }
}

/// A color stop of a gradient.
#[derive(Clone, Debug, PartialEq)]
pub struct ColorStop {
    pub color: Color,
    pub position: Option<Lp>,
}

/// `background-image`.
#[derive(Clone, Debug, PartialEq)]
pub enum BackgroundImage {
    Url(String),
    LinearGradient {
        /// CSS angle in degrees (0 = to top, 90 = to right).
        angle: f32,
        stops: Vec<ColorStop>,
        repeating: bool,
    },
    RadialGradient {
        stops: Vec<ColorStop>,
    },
}

/// `background-size`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BackgroundSize {
    Auto,
    Cover,
    Contain,
    Explicit(Size, Size),
}

/// One `box-shadow` entry.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoxShadow {
    pub offset_x: f32,
    pub offset_y: f32,
    pub blur: f32,
    pub spread: f32,
    pub color: Color,
    pub inset: bool,
}

/// An item of the `content` property.
#[derive(Clone, Debug, PartialEq)]
pub enum ContentItem {
    Text(String),
    Attr(String),
    OpenQuote,
    CloseQuote,
}

/// All computed properties of an element.
#[derive(Clone, Debug, PartialEq)]
pub struct ComputedStyle {
    pub display: Display,
    pub position: Position,
    pub float: Float,
    pub clear: Clear,
    pub z_index: Option<i32>,
    pub inset: [Size; 4],

    pub width: Size,
    pub height: Size,
    pub min_width: Size,
    pub min_height: Size,
    pub max_width: Option<Lp>,
    pub max_height: Option<Lp>,
    pub aspect_ratio: Option<f32>,
    pub box_sizing: BoxSizing,

    pub margin: [Size; 4],
    pub padding: [Lp; 4],
    pub border_width: [f32; 4],
    pub border_style: [BorderStyle; 4],
    pub border_color: [Color; 4],
    /// Corner radii: top-left, top-right, bottom-right, bottom-left.
    pub border_radius: [Lp; 4],

    pub color: Color,
    pub background_color: Color,
    pub background_image: Option<BackgroundImage>,
    pub background_repeat: BackgroundRepeat,
    pub background_position: (Lp, Lp),
    pub background_size: BackgroundSize,
    pub box_shadow: Vec<BoxShadow>,
    pub opacity: f32,
    pub visibility: Visibility,

    pub outline_width: f32,
    pub outline_style: BorderStyle,
    pub outline_color: Color,
    pub outline_offset: f32,

    pub font_family: Vec<String>,
    pub font_size: f32,
    pub font_weight: u16,
    pub font_style: FontStyle,
    pub line_height: LineHeight,
    pub text_align: TextAlign,
    pub text_decoration: TextDecoration,
    pub text_decoration_color: Option<Color>,
    pub text_transform: TextTransform,
    pub text_indent: Lp,
    pub text_overflow: TextOverflow,
    pub white_space: WhiteSpace,
    pub letter_spacing: f32,
    pub word_spacing: f32,
    pub vertical_align: VerticalAlign,

    pub list_style_type: ListStyleType,
    pub list_style_position: ListStylePosition,

    pub overflow_x: Overflow,
    pub overflow_y: Overflow,

    pub flex_direction: FlexDirection,
    pub flex_wrap: FlexWrap,
    pub justify_content: JustifyContent,
    pub align_items: AlignItems,
    pub align_self: AlignSelf,
    pub align_content: AlignContent,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Size,
    pub order: i32,
    pub row_gap: Lp,
    pub column_gap: Lp,

    pub object_fit: ObjectFit,
    pub border_collapse: BorderCollapse,
    pub border_spacing: f32,

    /// `content` for `::before`/`::after`; `None` means `normal`/`none`.
    pub content: Option<Vec<ContentItem>>,
}

/// Default font size in px.
pub const MEDIUM_FONT_SIZE: f32 = 16.0;

impl Default for ComputedStyle {
    fn default() -> Self {
        Self::initial()
    }
}

impl ComputedStyle {
    /// Initial values for every property.
    pub fn initial() -> Self {
        ComputedStyle {
            display: Display::Inline,
            position: Position::Static,
            float: Float::None,
            clear: Clear::None,
            z_index: None,
            inset: [Size::Auto; 4],
            width: Size::Auto,
            height: Size::Auto,
            min_width: Size::Auto,
            min_height: Size::Auto,
            max_width: None,
            max_height: None,
            aspect_ratio: None,
            box_sizing: BoxSizing::ContentBox,
            margin: [Size::Lp(Lp::ZERO); 4],
            padding: [Lp::ZERO; 4],
            border_width: [3.0; 4],
            border_style: [BorderStyle::None; 4],
            border_color: [Color::BLACK; 4],
            border_radius: [Lp::ZERO; 4],
            color: Color::BLACK,
            background_color: Color::TRANSPARENT,
            background_image: None,
            background_repeat: BackgroundRepeat::Repeat,
            background_position: (Lp::ZERO, Lp::ZERO),
            background_size: BackgroundSize::Auto,
            box_shadow: Vec::new(),
            opacity: 1.0,
            visibility: Visibility::Visible,
            outline_width: 3.0,
            outline_style: BorderStyle::None,
            outline_color: Color::BLACK,
            outline_offset: 0.0,
            font_family: vec!["serif".to_string()],
            font_size: MEDIUM_FONT_SIZE,
            font_weight: 400,
            font_style: FontStyle::Normal,
            line_height: LineHeight::Normal,
            text_align: TextAlign::Start,
            text_decoration: TextDecoration::default(),
            text_decoration_color: None,
            text_transform: TextTransform::None,
            text_indent: Lp::ZERO,
            text_overflow: TextOverflow::Clip,
            white_space: WhiteSpace::Normal,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            vertical_align: VerticalAlign::Baseline,
            list_style_type: ListStyleType::Disc,
            list_style_position: ListStylePosition::Outside,
            overflow_x: Overflow::Visible,
            overflow_y: Overflow::Visible,
            flex_direction: FlexDirection::Row,
            flex_wrap: FlexWrap::Nowrap,
            justify_content: JustifyContent::Normal,
            align_items: AlignItems::Normal,
            align_self: AlignSelf::Auto,
            align_content: AlignContent::Normal,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Size::Auto,
            order: 0,
            row_gap: Lp::ZERO,
            column_gap: Lp::ZERO,
            object_fit: ObjectFit::Fill,
            border_collapse: BorderCollapse::Separate,
            border_spacing: 0.0,
            content: None,
        }
    }

    /// A style with the inherited properties of `parent` and initial values
    /// for the rest (used for anonymous boxes and as the cascade start).
    pub fn inherit_from(parent: &ComputedStyle) -> Self {
        let mut s = Self::initial();
        s.copy_inherited(parent);
        s
    }

    /// Copies all inherited properties from `parent`.
    pub fn copy_inherited(&mut self, p: &ComputedStyle) {
        self.color = p.color;
        self.visibility = p.visibility;
        self.font_family = p.font_family.clone();
        self.font_size = p.font_size;
        self.font_weight = p.font_weight;
        self.font_style = p.font_style;
        self.line_height = p.line_height;
        self.text_align = p.text_align;
        self.text_decoration = p.text_decoration;
        self.text_decoration_color = p.text_decoration_color;
        self.text_transform = p.text_transform;
        self.text_indent = p.text_indent;
        self.white_space = p.white_space;
        self.letter_spacing = p.letter_spacing;
        self.word_spacing = p.word_spacing;
        self.list_style_type = p.list_style_type;
        self.list_style_position = p.list_style_position;
        self.border_collapse = p.border_collapse;
        self.border_spacing = p.border_spacing;
    }

    /// Border widths after applying `border-style: none`.
    pub fn used_border(&self) -> [f32; 4] {
        let mut b = self.border_width;
        for (i, w) in b.iter_mut().enumerate() {
            if !self.border_style[i].is_visible() {
                *w = 0.0;
            }
        }
        b
    }

    /// The used line height in px.
    pub fn line_height_px(&self) -> f32 {
        self.line_height.resolve(self.font_size)
    }

    pub fn is_bold(&self) -> bool {
        self.font_weight >= 600
    }

    pub fn is_italic(&self) -> bool {
        self.font_style != FontStyle::Normal
    }

    /// Whether the element establishes a new block formatting context.
    pub fn establishes_bfc(&self) -> bool {
        self.float != Float::None
            || self.position.is_out_of_flow()
            || self.overflow_x.clips()
            || self.overflow_y.clips()
            || matches!(
                self.display,
                Display::InlineBlock
                    | Display::FlowRoot
                    | Display::Flex
                    | Display::InlineFlex
                    | Display::TableCell
                    | Display::TableCaption
            )
    }

    /// Serialises one property by name (used by `dump-style` and tests).
    pub fn get(&self, name: &str) -> Option<String> {
        let s = match name {
            "display" => self.display.to_css().to_string(),
            "position" => self.position.to_css().to_string(),
            "float" => self.float.to_css().to_string(),
            "clear" => self.clear.to_css().to_string(),
            "z-index" => self.z_index.map_or("auto".into(), |z| z.to_string()),
            "top" => self.inset[0].to_css(),
            "right" => self.inset[1].to_css(),
            "bottom" => self.inset[2].to_css(),
            "left" => self.inset[3].to_css(),
            "width" => self.width.to_css(),
            "height" => self.height.to_css(),
            "min-width" => self.min_width.to_css(),
            "min-height" => self.min_height.to_css(),
            "max-width" => self.max_width.map_or("none".into(), |l| l.to_css()),
            "max-height" => self.max_height.map_or("none".into(), |l| l.to_css()),
            "aspect-ratio" => self.aspect_ratio.map_or("auto".into(), fmt_num),
            "box-sizing" => self.box_sizing.to_css().to_string(),
            "margin-top" => self.margin[0].to_css(),
            "margin-right" => self.margin[1].to_css(),
            "margin-bottom" => self.margin[2].to_css(),
            "margin-left" => self.margin[3].to_css(),
            "padding-top" => self.padding[0].to_css(),
            "padding-right" => self.padding[1].to_css(),
            "padding-bottom" => self.padding[2].to_css(),
            "padding-left" => self.padding[3].to_css(),
            "border-top-width" => format!("{}px", fmt_num(self.used_border()[0])),
            "border-right-width" => format!("{}px", fmt_num(self.used_border()[1])),
            "border-bottom-width" => format!("{}px", fmt_num(self.used_border()[2])),
            "border-left-width" => format!("{}px", fmt_num(self.used_border()[3])),
            "border-top-style" => self.border_style[0].to_css().to_string(),
            "border-right-style" => self.border_style[1].to_css().to_string(),
            "border-bottom-style" => self.border_style[2].to_css().to_string(),
            "border-left-style" => self.border_style[3].to_css().to_string(),
            "border-top-color" => self.border_color[0].to_css(),
            "border-right-color" => self.border_color[1].to_css(),
            "border-bottom-color" => self.border_color[2].to_css(),
            "border-left-color" => self.border_color[3].to_css(),
            "border-top-left-radius" => self.border_radius[0].to_css(),
            "border-top-right-radius" => self.border_radius[1].to_css(),
            "border-bottom-right-radius" => self.border_radius[2].to_css(),
            "border-bottom-left-radius" => self.border_radius[3].to_css(),
            "color" => self.color.to_css(),
            "background-color" => self.background_color.to_css(),
            "background-image" => match &self.background_image {
                None => "none".into(),
                Some(BackgroundImage::Url(u)) => format!("url({u})"),
                Some(BackgroundImage::LinearGradient { angle, stops, .. }) => format!(
                    "linear-gradient({}deg, {})",
                    fmt_num(*angle),
                    stops
                        .iter()
                        .map(|s| match s.position {
                            Some(p) => format!("{} {}", s.color.to_css(), p.to_css()),
                            None => s.color.to_css(),
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                Some(BackgroundImage::RadialGradient { .. }) => "radial-gradient(...)".into(),
            },
            "background-repeat" => self.background_repeat.to_css().to_string(),
            "background-position" => format!(
                "{} {}",
                self.background_position.0.to_css(),
                self.background_position.1.to_css()
            ),
            "background-size" => match self.background_size {
                BackgroundSize::Auto => "auto".into(),
                BackgroundSize::Cover => "cover".into(),
                BackgroundSize::Contain => "contain".into(),
                BackgroundSize::Explicit(w, h) => format!("{} {}", w.to_css(), h.to_css()),
            },
            "box-shadow" => {
                if self.box_shadow.is_empty() {
                    "none".into()
                } else {
                    self.box_shadow
                        .iter()
                        .map(|s| {
                            format!(
                                "{}{}px {}px {}px {}px {}",
                                if s.inset { "inset " } else { "" },
                                fmt_num(s.offset_x),
                                fmt_num(s.offset_y),
                                fmt_num(s.blur),
                                fmt_num(s.spread),
                                s.color.to_css()
                            )
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                }
            }
            "opacity" => fmt_num(self.opacity),
            "visibility" => self.visibility.to_css().to_string(),
            "outline-width" => format!("{}px", fmt_num(self.outline_width)),
            "outline-style" => self.outline_style.to_css().to_string(),
            "outline-color" => self.outline_color.to_css(),
            "outline-offset" => format!("{}px", fmt_num(self.outline_offset)),
            "font-family" => self.font_family.join(", "),
            "font-size" => format!("{}px", fmt_num(self.font_size)),
            "font-weight" => self.font_weight.to_string(),
            "font-style" => self.font_style.to_css().to_string(),
            "line-height" => match self.line_height {
                LineHeight::Normal => "normal".into(),
                LineHeight::Number(n) => fmt_num(n),
                LineHeight::Px(p) => format!("{}px", fmt_num(p)),
            },
            "text-align" => self.text_align.to_css().to_string(),
            "text-decoration-line" => {
                let d = self.text_decoration;
                let mut parts = Vec::new();
                if d.underline {
                    parts.push("underline");
                }
                if d.overline {
                    parts.push("overline");
                }
                if d.line_through {
                    parts.push("line-through");
                }
                if parts.is_empty() {
                    "none".into()
                } else {
                    parts.join(" ")
                }
            }
            "text-transform" => self.text_transform.to_css().to_string(),
            "text-indent" => self.text_indent.to_css(),
            "text-overflow" => self.text_overflow.to_css().to_string(),
            "white-space" => self.white_space.to_css().to_string(),
            "letter-spacing" => format!("{}px", fmt_num(self.letter_spacing)),
            "word-spacing" => format!("{}px", fmt_num(self.word_spacing)),
            "vertical-align" => match self.vertical_align {
                VerticalAlign::Baseline => "baseline".into(),
                VerticalAlign::Sub => "sub".into(),
                VerticalAlign::Super => "super".into(),
                VerticalAlign::TextTop => "text-top".into(),
                VerticalAlign::TextBottom => "text-bottom".into(),
                VerticalAlign::Middle => "middle".into(),
                VerticalAlign::Top => "top".into(),
                VerticalAlign::Bottom => "bottom".into(),
                VerticalAlign::Length(l) => format!("{}px", fmt_num(l)),
            },
            "list-style-type" => self.list_style_type.to_css().to_string(),
            "list-style-position" => self.list_style_position.to_css().to_string(),
            "overflow-x" => self.overflow_x.to_css().to_string(),
            "overflow-y" => self.overflow_y.to_css().to_string(),
            "flex-direction" => self.flex_direction.to_css().to_string(),
            "flex-wrap" => self.flex_wrap.to_css().to_string(),
            "justify-content" => self.justify_content.to_css().to_string(),
            "align-items" => self.align_items.to_css().to_string(),
            "align-self" => self.align_self.to_css().to_string(),
            "align-content" => self.align_content.to_css().to_string(),
            "flex-grow" => fmt_num(self.flex_grow),
            "flex-shrink" => fmt_num(self.flex_shrink),
            "flex-basis" => self.flex_basis.to_css(),
            "order" => self.order.to_string(),
            "row-gap" => self.row_gap.to_css(),
            "column-gap" => self.column_gap.to_css(),
            "object-fit" => self.object_fit.to_css().to_string(),
            "border-collapse" => self.border_collapse.to_css().to_string(),
            "border-spacing" => format!("{}px", fmt_num(self.border_spacing)),
            "content" => match &self.content {
                None => "normal".into(),
                Some(items) => items
                    .iter()
                    .map(|i| match i {
                        ContentItem::Text(t) => format!("\"{t}\""),
                        ContentItem::Attr(a) => format!("attr({a})"),
                        ContentItem::OpenQuote => "open-quote".into(),
                        ContentItem::CloseQuote => "close-quote".into(),
                    })
                    .collect::<Vec<_>>()
                    .join(" "),
            },
            _ => return None,
        };
        Some(s)
    }

    /// Names of all properties understood by [`ComputedStyle::get`].
    pub const PROPERTY_NAMES: &'static [&'static str] = &[
        "display",
        "position",
        "float",
        "clear",
        "z-index",
        "top",
        "right",
        "bottom",
        "left",
        "width",
        "height",
        "min-width",
        "min-height",
        "max-width",
        "max-height",
        "aspect-ratio",
        "box-sizing",
        "margin-top",
        "margin-right",
        "margin-bottom",
        "margin-left",
        "padding-top",
        "padding-right",
        "padding-bottom",
        "padding-left",
        "border-top-width",
        "border-right-width",
        "border-bottom-width",
        "border-left-width",
        "border-top-style",
        "border-right-style",
        "border-bottom-style",
        "border-left-style",
        "border-top-color",
        "border-right-color",
        "border-bottom-color",
        "border-left-color",
        "border-top-left-radius",
        "border-top-right-radius",
        "border-bottom-right-radius",
        "border-bottom-left-radius",
        "color",
        "background-color",
        "background-image",
        "background-repeat",
        "background-position",
        "background-size",
        "box-shadow",
        "opacity",
        "visibility",
        "outline-width",
        "outline-style",
        "outline-color",
        "outline-offset",
        "font-family",
        "font-size",
        "font-weight",
        "font-style",
        "line-height",
        "text-align",
        "text-decoration-line",
        "text-transform",
        "text-indent",
        "text-overflow",
        "white-space",
        "letter-spacing",
        "word-spacing",
        "vertical-align",
        "list-style-type",
        "list-style-position",
        "overflow-x",
        "overflow-y",
        "flex-direction",
        "flex-wrap",
        "justify-content",
        "align-items",
        "align-self",
        "align-content",
        "flex-grow",
        "flex-shrink",
        "flex-basis",
        "order",
        "row-gap",
        "column-gap",
        "object-fit",
        "border-collapse",
        "border-spacing",
        "content",
    ];
}
