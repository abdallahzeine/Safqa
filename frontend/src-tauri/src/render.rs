//! Rasterize receipt documents using only the bundled font faces.

use cosmic_text::{
    Align as TextAlign, Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, SwashCache,
    Weight, Wrap, fontdb,
};

use crate::documents::{Align, Doc, Line, Size};

/// Blank paper kept around everything printed, in pixels.
struct Padding {
    side: i32,
    top: i32,
    bottom: i32,
}

const PADDING_80MM: Padding = Padding {
    side: 24,
    top: 24,
    bottom: 32,
};
const PADDING_58MM: Padding = Padding {
    side: 16,
    top: 16,
    bottom: 24,
};
const COLUMN_GAP: i32 = 8;
const INK_THRESHOLD: u8 = 128;
const FONT_FAMILY: &str = "Noto Sans Arabic";

pub enum Paper {
    Mm80,
    Mm58,
}

/// Rows run top to bottom, with the leftmost pixel in the high bit of each byte.
/// A set bit means black. Each row occupies `width.div_ceil(8)` bytes.
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bits: Vec<u8>,
}

impl Image {
    pub fn is_black(&self, x: u32, y: u32) -> bool {
        x < self.width
            && y < self.height
            && self.bits[self.byte_index(x, y)] & (0x80 >> (x % 8)) != 0
    }

    fn byte_index(&self, x: u32, y: u32) -> usize {
        y as usize * self.width.div_ceil(8) as usize + (x / 8) as usize
    }

    fn set_black(&mut self, x: i32, y: i32) {
        let (x, y) = (x as u32, y as u32);
        if x < self.width && y < self.height {
            let index = self.byte_index(x, y);
            self.bits[index] |= 0x80 >> (x % 8);
        }
    }
}

/// Draws a document at the paper's printable width, using logical alignment for its direction.
pub fn render_doc(doc: &Doc, paper: Paper, rtl: bool) -> Image {
    let (width, normal, padding) = match paper {
        Paper::Mm80 => (576u32, Metrics::new(23.0, 34.0), PADDING_80MM),
        Paper::Mm58 => (384u32, Metrics::new(20.0, 30.0), PADDING_58MM),
    };
    let mut db = fontdb::Database::new();
    db.load_font_data(include_bytes!("../fonts/NotoSansArabic-Regular.ttf").to_vec());
    db.load_font_data(include_bytes!("../fonts/NotoSansArabic-Bold.ttf").to_vec());
    let locale = if rtl { "ar" } else { "en" };
    let height = (padding.top + padding.bottom) as u32;
    let mut renderer = Renderer {
        fonts: FontSystem::new_with_locale_and_db(locale.to_owned(), db),
        cache: SwashCache::new(),
        image: Image {
            width,
            height,
            bits: vec![0; (width.div_ceil(8) * height) as usize],
        },
        normal,
        padding,
        rtl,
    };
    for line in &doc.lines {
        renderer.draw_line(line);
    }
    renderer.image
}

struct Renderer {
    fonts: FontSystem,
    cache: SwashCache,
    image: Image,
    normal: Metrics,
    padding: Padding,
    rtl: bool,
}

impl Renderer {
    fn add_height(&mut self, height: i32) -> i32 {
        // The bottom padding stays available below every new line.
        let top = self.image.height as i32 - self.padding.bottom;
        self.image.height += height as u32;
        let bytes = self.image.width.div_ceil(8) as usize * self.image.height as usize;
        self.image.bits.resize(bytes, 0);
        top
    }

    fn draw_line(&mut self, line: &Line) {
        let side = self.padding.side;
        let width = self.image.width as i32 - 2 * side;
        match line {
            Line::Text {
                text,
                align,
                size,
                bold,
            } => {
                let metrics = match size {
                    Size::Normal => self.normal,
                    Size::Large => {
                        Metrics::new(self.normal.font_size * 1.5, self.normal.line_height * 1.5)
                    }
                };
                let buffer = self.layout(text, width, metrics, *align, *bold);
                let top = self.add_height(text_height(&buffer, metrics));
                self.draw_text(&buffer, side, top);
            }
            Line::Row { label, value, bold } => self.draw_row(label, value, width, *bold),
            Line::Rule => {
                let height = self.normal.line_height as i32 / 2;
                let y = self.add_height(height) + height / 2;
                for x in 0..width {
                    if x % 12 < 8 {
                        self.image.set_black(side + x, y);
                    }
                }
            }
            Line::Gap => {
                self.add_height(self.normal.line_height as i32);
            }
        }
    }

    fn draw_row(&mut self, label: &str, value: &str, width: i32, bold: bool) {
        let line_height = self.normal.line_height as i32;
        let value_buffer = self.layout(value, width, self.normal, Align::End, bold);
        let value_height = text_height(&value_buffer, self.normal);
        let value_width = value_buffer
            .layout_runs()
            .next()
            .map_or(0, |run| run.line_w.ceil() as i32);
        let available = if value_height == line_height && value_width > 0 {
            width - value_width - COLUMN_GAP
        } else {
            width
        };
        let mut label_buffer =
            self.layout(label, available.max(1), self.normal, Align::Start, bold);
        // Wrapping can still leave a glyph wider than a very narrow column.
        let share_last_line = value_height == line_height
            && available > 0
            && label_buffer
                .layout_runs()
                .all(|run| run.line_w <= available as f32);
        let label_width = if share_last_line { available } else { width };
        if label_width != available {
            label_buffer.set_size(Some(label_width as f32), None);
            label_buffer.shape_until_scroll(&mut self.fonts, false);
        }

        let side = self.padding.side;
        let label_x = side + if self.rtl { width - label_width } else { 0 };
        let label_height = text_height(&label_buffer, self.normal);
        let value_top = if label.is_empty() {
            0
        } else if share_last_line {
            label_height - value_height
        } else {
            label_height
        };
        let top = self.add_height(value_top + value_height);
        self.draw_text(&label_buffer, label_x, top);
        self.draw_text(&value_buffer, side, top + value_top);
    }

    fn layout(
        &mut self,
        text: &str,
        width: i32,
        metrics: Metrics,
        align: Align,
        bold: bool,
    ) -> Buffer {
        let align = match (align, self.rtl) {
            (Align::Start, false) | (Align::End, true) => TextAlign::Left,
            (Align::Start, true) | (Align::End, false) => TextAlign::Right,
            (Align::Center, _) => TextAlign::Center,
        };
        let weight = if bold { Weight::BOLD } else { Weight::NORMAL };
        let attrs = Attrs::new()
            .family(Family::Name(FONT_FAMILY))
            .weight(weight);
        let mut buffer = Buffer::new_empty(metrics);
        buffer.set_size(Some(width as f32), None);
        buffer.set_wrap(Wrap::WordOrGlyph);
        let directed = directed_text(text, self.rtl);
        buffer.set_text(&directed, &attrs, Shaping::Advanced, Some(align));
        buffer.shape_until_scroll(&mut self.fonts, false);
        buffer
    }

    fn draw_text(&mut self, buffer: &Buffer, left: i32, top: i32) {
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                let glyph = glyph.physical((left as f32, top as f32 + run.line_y), 1.0);
                self.cache.with_pixels(
                    &mut self.fonts,
                    glyph.cache_key,
                    Color::rgb(0, 0, 0),
                    |x, y, color| {
                        if color.a() >= INK_THRESHOLD {
                            self.image.set_black(glyph.x + x, glyph.y + y);
                        }
                    },
                );
            }
        }
    }
}

fn directed_text(text: &str, rtl: bool) -> String {
    let mark = if rtl { '\u{200F}' } else { '\u{200E}' };
    let mut out = String::with_capacity(text.len() + mark.len_utf8());
    for (index, part) in text.split('\n').enumerate() {
        if index > 0 {
            out.push('\n');
        }
        if !part.is_empty() {
            out.push(mark);
            out.push_str(part);
        }
    }
    out
}

fn text_height(buffer: &Buffer, metrics: Metrics) -> i32 {
    buffer
        .layout_runs()
        .last()
        .map_or(metrics.line_height, |run| run.line_top + run.line_height)
        .ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::{Image, Paper, render_doc};
    use crate::documents::{Align, Doc, Line, Size};

    fn text(text: &str, align: Align) -> Line {
        Line::Text {
            text: text.to_owned(),
            align,
            size: Size::Normal,
            bold: false,
        }
    }

    fn ink(image: &Image) -> Vec<(u32, u32)> {
        (0..image.height)
            .flat_map(|y| (0..image.width).map(move |x| (x, y)))
            .filter(|&(x, y)| image.is_black(x, y))
            .collect()
    }

    fn ink_bounds(pixels: &[(u32, u32)]) -> (u32, u32, u32, u32) {
        (
            pixels.iter().map(|p| p.0).min().unwrap(),
            pixels.iter().map(|p| p.0).max().unwrap(),
            pixels.iter().map(|p| p.1).min().unwrap(),
            pixels.iter().map(|p| p.1).max().unwrap(),
        )
    }

    #[test]
    fn each_paper_has_its_thermal_print_width() {
        let doc = Doc {
            lines: vec![Line::Rule],
        };
        assert_eq!(render_doc(&doc, Paper::Mm80, false).width, 576);
        assert_eq!(render_doc(&doc, Paper::Mm58, false).width, 384);
    }

    #[test]
    fn each_extra_text_line_adds_one_line_height() {
        let height = |n| {
            let doc = Doc {
                lines: vec![text("Soap", Align::Start); n],
            };
            render_doc(&doc, Paper::Mm80, false).height
        };

        let line_height = height(1) - height(0);
        assert!(line_height > 0);
        assert_eq!(height(3) - height(2), line_height);
    }

    #[test]
    fn rtl_text_places_start_at_the_right_and_end_at_the_left() {
        for (align, on_right) in [(Align::Start, true), (Align::End, false)] {
            let doc = Doc {
                lines: vec![text("شكراً لكم", align)],
            };
            let image = render_doc(&doc, Paper::Mm80, true);
            let pixels = ink(&image);

            assert!(!pixels.is_empty());
            assert!(
                pixels
                    .iter()
                    .all(|&(x, _)| (x >= image.width / 2) == on_right)
            );
        }
    }

    #[test]
    fn rtl_row_puts_the_label_on_the_right_and_the_value_on_the_left() {
        let row = |label: &str, value: &str| {
            render_doc(
                &Doc {
                    lines: vec![Line::Row {
                        label: label.to_owned(),
                        value: value.to_owned(),
                        bold: true,
                    }],
                },
                Paper::Mm80,
                true,
            )
        };
        let image = row("المجموع", "4,000.00");
        let (left, right): (Vec<_>, Vec<_>) = ink(&image)
            .into_iter()
            .partition(|&(x, _)| x < image.width / 2);

        assert!(!left.is_empty() && !right.is_empty());
        assert_eq!(ink_bounds(&left), ink_bounds(&ink(&row("", "4,000.00"))));
        assert_eq!(ink_bounds(&right), ink_bounds(&ink(&row("المجموع", ""))));
    }

    #[test]
    fn a_long_name_wraps_to_a_second_line_within_the_paper() {
        let short = text("W", Align::Start);
        let one_line = render_doc(
            &Doc {
                lines: vec![short.clone()],
            },
            Paper::Mm80,
            false,
        );
        let two_lines = render_doc(
            &Doc {
                lines: vec![short; 2],
            },
            Paper::Mm80,
            false,
        );
        let wrapped = render_doc(
            &Doc {
                lines: vec![text(&"W".repeat(40), Align::Start)],
            },
            Paper::Mm80,
            false,
        );

        assert!(wrapped.height > one_line.height);
        assert_eq!(wrapped.height, two_lines.height);
        let pixels = ink(&wrapped);
        // There is ink below the first line, which ends where the 32 px bottom padding starts.
        assert!(pixels.iter().any(|&(_, y)| y >= one_line.height - 32));
        assert!(pixels.iter().all(|&(x, _)| x > 0 && x < wrapped.width - 1));
        // The 24 px padding on the left and on the right stays blank.
        assert!(
            pixels
                .iter()
                .all(|&(x, _)| x >= 24 && x < wrapped.width - 24)
        );
        assert_eq!(
            wrapped.bits.len(),
            (wrapped.width.div_ceil(8) * wrapped.height) as usize
        );
        assert!((0..wrapped.height).all(|y| !wrapped.is_black(wrapped.width, y)));
    }

    fn shift_matches(haystack: &Image, needle: &Image, dx: i32) -> bool {
        let pixels = ink(needle);
        !pixels.is_empty()
            && pixels.iter().all(|&(x, y)| {
                let target_x = x as i32 + dx;
                target_x >= 0 && haystack.is_black(target_x as u32, y)
            })
    }

    fn matches_shifted_glyphs(haystack: &Image, needle: &Image, dx: i32) -> bool {
        let pixels = ink(needle);
        if pixels.is_empty() {
            return false;
        }
        let hits = pixels
            .iter()
            .filter(|&&(x, y)| {
                let tx = x as i32 + dx;
                (-1..=1).any(|ox| {
                    (-1..=1).any(|oy| {
                        let nx = tx + ox;
                        let ny = y as i32 + oy;
                        nx >= 0 && ny >= 0 && haystack.is_black(nx as u32, ny as u32)
                    })
                })
            })
            .count();
        hits * 100 >= pixels.len() * 95
    }

    fn image_digest(image: &Image) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(image.width.to_le_bytes());
        hasher.update(image.height.to_le_bytes());
        hasher.update(&image.bits);
        format!("{:x}", hasher.finalize())
    }

    #[test]
    fn english_line_with_arabic_name_places_number_at_left_and_name_at_right() {
        let full = render_doc(
            &Doc {
                lines: vec![text("#3 · أحمد", Align::Start)],
            },
            Paper::Mm80,
            false,
        );
        let prefix = render_doc(
            &Doc {
                lines: vec![text("#3", Align::Start)],
            },
            Paper::Mm80,
            false,
        );
        let name = render_doc(
            &Doc {
                lines: vec![text("أحمد", Align::Start)],
            },
            Paper::Mm80,
            false,
        );

        let (full_min_x, full_max_x, _, _) = ink_bounds(&ink(&full));
        let (prefix_min_x, prefix_max_x, _, _) = ink_bounds(&ink(&prefix));
        let (name_min_x, name_max_x, _, _) = ink_bounds(&ink(&name));

        assert_eq!(full_min_x, prefix_min_x);
        assert!(shift_matches(&full, &prefix, 0));
        let name_shift = full_max_x as i32 - name_max_x as i32;
        assert!(name_min_x as i32 + name_shift > prefix_max_x as i32);
        assert!(matches_shifted_glyphs(&full, &name, name_shift));
    }

    #[test]
    fn arabic_line_with_english_name_places_number_at_right_and_name_at_left() {
        let full = render_doc(
            &Doc {
                lines: vec![text("#3 · Ahmad", Align::Start)],
            },
            Paper::Mm80,
            true,
        );
        let prefix = render_doc(
            &Doc {
                lines: vec![text("#3", Align::Start)],
            },
            Paper::Mm80,
            true,
        );
        let name = render_doc(
            &Doc {
                lines: vec![text("Ahmad", Align::Start)],
            },
            Paper::Mm80,
            true,
        );

        let (full_min_x, full_max_x, _, _) = ink_bounds(&ink(&full));
        let (prefix_min_x, prefix_max_x, _, _) = ink_bounds(&ink(&prefix));
        let (name_min_x, name_max_x, _, _) = ink_bounds(&ink(&name));

        assert_eq!(full_max_x, prefix_max_x);
        assert!(shift_matches(&full, &prefix, 0));
        let name_shift = full_min_x as i32 - name_min_x as i32;
        assert!((name_max_x as i32 + name_shift) < prefix_min_x as i32);
        assert!(matches_shifted_glyphs(&full, &name, name_shift));
    }

    #[test]
    fn english_row_value_with_arabic_name_places_number_left_of_name() {
        let full = render_doc(
            &Doc {
                lines: vec![Line::Row {
                    label: "Shift".to_owned(),
                    value: "#3 · أحمد".to_owned(),
                    bold: false,
                }],
            },
            Paper::Mm80,
            false,
        );
        let label_only = render_doc(
            &Doc {
                lines: vec![Line::Row {
                    label: "Shift".to_owned(),
                    value: String::new(),
                    bold: false,
                }],
            },
            Paper::Mm80,
            false,
        );
        let prefix = render_doc(
            &Doc {
                lines: vec![text("#3", Align::Start)],
            },
            Paper::Mm80,
            false,
        );
        let name_end = render_doc(
            &Doc {
                lines: vec![text("أحمد", Align::End)],
            },
            Paper::Mm80,
            false,
        );

        let (_, label_max_x, _, _) = ink_bounds(&ink(&label_only));
        let value_pixels: Vec<_> = ink(&full)
            .into_iter()
            .filter(|&(x, _)| x > label_max_x)
            .collect();
        let (val_min_x, val_max_x, _, _) = ink_bounds(&value_pixels);
        let (prefix_min_x, prefix_max_x, _, _) = ink_bounds(&ink(&prefix));
        let (name_min_x, name_max_x, _, _) = ink_bounds(&ink(&name_end));

        assert_eq!(val_max_x, name_max_x);
        assert!(shift_matches(&full, &name_end, 0));
        let prefix_shift = val_min_x as i32 - prefix_min_x as i32;
        assert!((prefix_max_x as i32 + prefix_shift) < name_min_x as i32);
        assert!(matches_shifted_glyphs(&full, &prefix, prefix_shift));
    }

    #[test]
    fn single_script_lines_keep_the_same_dots() {
        let english_receipt = Doc {
            lines: vec![
                Line::Text {
                    text: "Test Shop".to_owned(),
                    align: Align::Center,
                    size: Size::Large,
                    bold: true,
                },
                Line::Row {
                    label: "Order".to_owned(),
                    value: "#1".to_owned(),
                    bold: false,
                },
                Line::Row {
                    label: "Cashier".to_owned(),
                    value: "أحمد".to_owned(),
                    bold: false,
                },
                Line::Rule,
                text("Soap (Bar)", Align::Start),
                Line::Row {
                    label: "1 × 4,000.00".to_owned(),
                    value: "4,000.00".to_owned(),
                    bold: false,
                },
                Line::Rule,
                Line::Row {
                    label: "Total".to_owned(),
                    value: "4,000.00".to_owned(),
                    bold: true,
                },
                text("شكراً لكم", Align::Center),
                Line::Gap,
                text("Thank you", Align::Center),
            ],
        };
        let arabic_only = Doc {
            lines: vec![
                Line::Text {
                    text: "بقالة الياسمين".to_owned(),
                    align: Align::Center,
                    size: Size::Large,
                    bold: true,
                },
                Line::Row {
                    label: "أمين الصندوق".to_owned(),
                    value: "أحمد".to_owned(),
                    bold: false,
                },
                Line::Rule,
                text("صابون", Align::Start),
                Line::Row {
                    label: "المجموع".to_owned(),
                    value: "4,000.00".to_owned(),
                    bold: true,
                },
                text("شكراً لكم", Align::Center),
            ],
        };

        let en_80 = render_doc(&english_receipt, Paper::Mm80, false);
        let ar_80 = render_doc(&arabic_only, Paper::Mm80, true);
        let empty_ltr = render_doc(&Doc { lines: vec![text("", Align::Start)] }, Paper::Mm80, false);
        let empty_rtl = render_doc(&Doc { lines: vec![text("", Align::Start)] }, Paper::Mm80, true);
        assert!(ink(&empty_ltr).is_empty());
        assert!(ink(&empty_rtl).is_empty());
        assert_eq!(
            image_digest(&en_80),
            "fba83e1353779d4a9a3788cf345df976aaf36d9396b3d859243286207d12710f"
        );
        assert_eq!(
            image_digest(&ar_80),
            "218af51957b407c9a64379482270d3734050abf654f4892fcdd02ff87ac52a13"
        );
    }
}
