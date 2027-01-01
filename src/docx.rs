//! A small native WordprocessingML writer. Reports are editable, contain
//! only embedded PNGs, and do not require an office suite on the workstation.
use anyhow::{Result, ensure};
use flate2::{Compression, write::DeflateEncoder};
use std::{fmt::Write as _, io::Write as _, path::Path};
const HEADER: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#;
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const PR: &str = r#"<w:rFonts w:ascii="SimSun" w:hAnsi="SimSun" w:eastAsia="宋体" w:cs="SimSun"/>"#;
const WIDTH: u32 = 9600;
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\t' | '\r' => out.push(' '),
            c if c >= ' ' && c != '\u{fffe}' && c != '\u{ffff}' => out.push(c),
            _ => {}
        }
    }
    out
}
fn u16le(b: &mut Vec<u8>, n: u16) {
    b.extend_from_slice(&n.to_le_bytes());
}
fn u32le(b: &mut Vec<u8>, n: u32) {
    b.extend_from_slice(&n.to_le_bytes());
}
#[derive(Default)]
struct Zip {
    b: Vec<u8>,
    index: Vec<u8>,
    count: u16,
}
impl Zip {
    fn part(&mut self, path: &str, data: &[u8], deflate: bool) -> Result<()> {
        let packed;
        let bytes = if deflate {
            let mut z = DeflateEncoder::new(Vec::new(), Compression::fast());
            z.write_all(data)?;
            packed = z.finish()?;
            &packed[..]
        } else {
            data
        };
        ensure!(
            self.count < 65534 && self.b.len() + bytes.len() < 2_000_000_000,
            "报告过大，请按方案导出"
        );
        let crc = crc32fast::hash(data);
        let offset = self.b.len() as u32;
        let mut fields = vec![];
        for field in [20, 2048, if deflate { 8 } else { 0 }, 0, 33] {
            u16le(&mut fields, field);
        }
        for field in [crc, bytes.len() as u32, data.len() as u32] {
            u32le(&mut fields, field);
        }
        u16le(&mut fields, path.len() as u16);
        u16le(&mut fields, 0);
        u32le(&mut self.b, 0x04034b50);
        self.b.extend_from_slice(&fields);
        self.b.extend_from_slice(path.as_bytes());
        self.b.extend_from_slice(bytes);
        u32le(&mut self.index, 0x02014b50);
        u16le(&mut self.index, 20);
        self.index.extend(fields);
        self.index.extend([0; 10]);
        u32le(&mut self.index, offset);
        self.index.extend_from_slice(path.as_bytes());
        self.count += 1;
        Ok(())
    }
    fn xml(&mut self, name: &str, content: &str) -> Result<()> {
        self.part(name, format!("{HEADER}{content}").as_bytes(), true)
    }
    fn finish(mut self, path: &Path) -> Result<()> {
        let offset = self.b.len() as u32;
        let len = self.index.len() as u32;
        self.b.append(&mut self.index);
        u32le(&mut self.b, 0x06054b50);
        u32le(&mut self.b, 0);
        u16le(&mut self.b, self.count);
        u16le(&mut self.b, self.count);
        u32le(&mut self.b, len);
        u32le(&mut self.b, offset);
        u16le(&mut self.b, 0);
        crate::archive::write_all(path, &self.b)
    }
}
pub struct Picture {
    pub png: Vec<u8>,
    w: u32,
    h: u32,
}
impl Picture {
    /// GPU camera layers share the simulation resolution. Restore the
    /// sensor's aspect ratio for print just as in the on-screen video wall.
    pub fn aspect(mut self, width: u32, height: u32) -> Self {
        if width > 0 && height > 0 {
            self.w = width;
            self.h = height;
        }
        self
    }
    pub fn rgb(w: u32, h: u32, pixels: &[u8]) -> Result<Self> {
        let mut png = vec![];
        let mut encoder = png::Encoder::new(&mut png, w, h);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Balanced);
        let mut output = encoder.write_header()?;
        output.write_image_data(pixels)?;
        output.finish()?;
        Ok(Self { png, w, h })
    }
}
#[derive(Default)]
pub struct Doc {
    body: String,
    rels: String,
    zip: Zip,
    images: usize,
    figures: usize,
}
impl Doc {
    fn text(&mut self, style: &str, t: &str) {
        let t = escape(t);
        write!(&mut self.body,r#"<w:p><w:pPr><w:pStyle w:val="{style}"/></w:pPr><w:r><w:t xml:space="preserve">{t}</w:t></w:r></w:p>"#).unwrap();
    }
    pub fn para(&mut self, t: &str) {
        self.text("Normal", t);
    }
    pub fn page(&mut self, t: &str) {
        self.text("Heading1", t);
    }
    pub fn sub(&mut self, t: &str) {
        self.text("Heading2", t);
    }
    pub fn note(&mut self, t: &str) {
        self.text("Note", t);
    }
    pub fn cover(&mut self, title: &str, sub: &str, name: &str) {
        self.text("Title", title);
        self.text("Subtitle", sub);
        self.text("Project", name);
        let stamp = rusqlite::Connection::open_in_memory()
            .ok()
            .and_then(|db| {
                db.query_row(
                    "SELECT strftime('%Y年%m月%d日','now','localtime')",
                    [],
                    |r| r.get::<_, String>(0),
                )
                .ok()
            })
            .unwrap_or_default();
        self.text(
            "Date",
            &format!("UW Vision Studio {}     {stamp}", env!("CARGO_PKG_VERSION")),
        );
    }
    pub fn table(&mut self, head: &[&str], widths: &[u32], rows: &[Vec<String>], left: &[usize]) {
        if rows.is_empty() {
            return;
        }
        assert_eq!(head.len(), widths.len());
        let total = widths.iter().sum::<u32>();
        let mut cols: Vec<_> = widths.iter().map(|v| v * WIDTH / total).collect();
        let extra = WIDTH - cols.iter().sum::<u32>();
        cols[0] += extra;
        let doc = &mut self.body;
        write!(doc,r#"<w:tbl><w:tblPr><w:tblW w:w="{WIDTH}" w:type="dxa"/><w:jc w:val="center"/><w:tblBorders>"#).unwrap();
        for k in ["top", "left", "bottom", "right", "insideH", "insideV"] {
            write!(doc, r#"<w:{k} w:val="single" w:sz="6" w:color="D9D9D9"/>"#).unwrap();
        }
        doc.push_str(r#"</w:tblBorders><w:tblLayout w:type="fixed"/><w:tblCellMar><w:top w:w="56" w:type="dxa"/><w:left w:w="66" w:type="dxa"/><w:bottom w:w="56" w:type="dxa"/><w:right w:w="66" w:type="dxa"/></w:tblCellMar></w:tblPr><w:tblGrid>"#);
        for w in &cols {
            write!(doc, r#"<w:gridCol w:w="{w}"/>"#).unwrap();
        }
        doc.push_str("</w:tblGrid>");
        let header = head.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for (j, fields) in std::iter::once(&header).chain(rows).enumerate() {
            assert_eq!(cols.len(), fields.len());
            let strong = if j == 0 { "<w:b/>" } else { "" };
            let repeat = if j == 0 { "<w:tblHeader/>" } else { "" };
            let fill = if j == 0 { "E3EAF1" } else { "FFFFFF" };
            write!(doc, "<w:tr><w:trPr><w:cantSplit/>{repeat}</w:trPr>").unwrap();
            for (k, (w, v)) in cols.iter().zip(fields).enumerate() {
                let t = escape(v);
                let align = if left.contains(&k) && j != 0 {
                    "left"
                } else {
                    "center"
                };
                write!(doc,r#"<w:tc><w:tcPr><w:tcW w:w="{w}" w:type="dxa"/><w:shd w:val="clear" w:fill="{fill}"/><w:vAlign w:val="center"/></w:tcPr><w:p><w:pPr><w:pStyle w:val="Cell"/><w:jc w:val="{align}"/></w:pPr><w:r><w:rPr>{strong}</w:rPr><w:t>{t}</w:t></w:r></w:p></w:tc>"#).unwrap();
            }
            doc.push_str("</w:tr>");
        }
        doc.push_str("</w:tbl>");
    }
    pub fn pictures(
        &mut self,
        items: &[(&Picture, &str)],
        width: f32,
        caption: &str,
    ) -> Result<()> {
        let mut row = String::from(r#"<w:p><w:pPr><w:pStyle w:val="Picture"/></w:pPr>"#);
        for (k, (pic, label)) in items.iter().enumerate() {
            if k > 0 {
                row.push_str(r#"<w:r><w:t xml:space="preserve">    </w:t></w:r>"#);
            }
            let w = if items.len() == 2 {
                let ratio = items
                    .iter()
                    .map(|(a, _)| a.w as f32 / a.h as f32)
                    .fold(0_f32, f32::max);
                let limit = (width / ratio).min(154.);
                limit * pic.w as f32 / pic.h as f32
            } else {
                width
            };
            let x = (w * 12700.) as u64;
            let y = x * pic.h as u64 / pic.w as u64;
            self.images += 1;
            let n = self.images;
            let label = escape(label);
            self.zip
                .part(&format!("word/media/figure{n}.png"), &pic.png, false)?;
            write!(
                &mut self.rels,
                r#"<Relationship Id="fig{n}" Type="{R}/image" Target="media/figure{n}.png"/>"#
            )?;
            write!(
                row,
                r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{x}" cy="{y}"/><wp:docPr id="{n}" name="Figure {n}" descr="{label}"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect="1"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{n}" name="figure{n}.png"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed="fig{n}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{x}" cy="{y}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing></w:r>"#
            )?;
        }
        row.push_str("</w:p>");
        self.body.push_str(&row);
        self.figures += 1;
        self.text("Caption", &format!("图 {}　{caption}", self.figures));
        Ok(())
    }
    pub fn prepend(&mut self, mut first: Doc) {
        assert!(first.images == 0);
        first.body.push_str(&self.body);
        self.body = first.body;
    }
    pub fn save(mut self, path: &Path) -> Result<()> {
        let doc = format!(
            r#"<w:document xmlns:w="{W}" xmlns:r="{R}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>{}<w:sectPr><w:footerReference w:type="default" r:id="footer"/><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1080" w:right="1320" w:bottom="1080" w:left="1320" w:header="570" w:footer="565" w:gutter="0"/><w:titlePg/></w:sectPr></w:body></w:document>"#,
            self.body
        );
        let footer = format!(
            r#"<w:ftr xmlns:w="{W}"><w:p><w:pPr><w:pStyle w:val="Cell"/><w:jc w:val="center"/></w:pPr><w:r><w:t>第 </w:t></w:r><w:fldSimple w:instr=" PAGE "><w:r><w:t>1</w:t></w:r></w:fldSimple><w:r><w:t> 页</w:t></w:r></w:p></w:ftr>"#
        );
        let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Default Extension="png" ContentType="image/png"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/><Override PartName="/word/footer1.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/><Override PartName="/word/settings.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"/></Types>"#;
        self.zip.xml("[Content_Types].xml", types)?;
        self.zip.xml("_rels/.rels",&format!(r#"<Relationships xmlns="{REL}"><Relationship Id="main" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#))?;
        self.zip.xml("word/_rels/document.xml.rels",&format!(r#"<Relationships xmlns="{REL}"><Relationship Id="styles" Type="{R}/styles" Target="styles.xml"/><Relationship Id="settings" Type="{R}/settings" Target="settings.xml"/><Relationship Id="footer" Type="{R}/footer" Target="footer1.xml"/>{}</Relationships>"#,self.rels))?;
        self.zip.xml("word/settings.xml",&format!(r#"<w:settings xmlns:w="{W}"><w:defaultTabStop w:val="420"/><w:compat><w:compatSetting w:name="compatibilityMode" w:uri="http://schemas.microsoft.com/office/word" w:val="15"/></w:compat></w:settings>"#))?;
        self.zip.xml("word/styles.xml", &styles())?;
        self.zip.xml("word/footer1.xml", &footer)?;
        self.zip.xml("word/document.xml", &doc)?;
        self.zip.finish(path)
    }
}
fn styles() -> String {
    let mut out = format!(
        r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr>{PR}<w:color w:val="000000"/><w:sz w:val="24"/><w:lang w:val="en-US" w:eastAsia="zh-CN"/></w:rPr></w:rPrDefault></w:docDefaults>"#
    );
    for (id, name, size, bold, before, after, spacing, align) in [
        ("Normal", "Normal", 24, false, 65, 100, 312, "both"),
        ("Title", "Title", 54, true, 3560, 400, 312, "center"),
        ("Subtitle", "Subtitle", 33, false, 120, 110, 312, "center"),
        (
            "Project",
            "Project name",
            28,
            false,
            1950,
            160,
            312,
            "center",
        ),
        ("Date", "Release date", 24, false, 90, 160, 312, "center"),
        ("Heading1", "heading 1", 34, true, 0, 190, 312, "left"),
        ("Heading2", "heading 2", 28, true, 160, 112, 312, "left"),
        ("Caption", "caption", 21, false, 40, 125, 254, "center"),
        ("Picture", "Picture", 18, false, 99, 0, 240, "center"),
        ("Cell", "Table cell", 20, false, 0, 0, 245, "center"),
        ("Note", "Figure note", 21, false, 105, 80, 272, "left"),
    ] {
        let default = if id == "Normal" {
            r#"w:default="1""#
        } else {
            ""
        };
        let b = if bold { "<w:b/>" } else { "" };
        let keep = if matches!(id, "Heading1" | "Heading2" | "Picture") {
            "<w:keepNext/><w:keepLines/>"
        } else {
            ""
        };
        let page = if id == "Heading1" {
            "<w:pageBreakBefore/>"
        } else {
            ""
        };
        let indent = if id == "Normal" {
            r#"<w:ind w:firstLineChars="200" w:firstLine="480"/>"#
        } else {
            r#"<w:ind w:firstLineChars="0" w:firstLine="0"/>"#
        };
        let level = match id {
            "Heading1" => r#"<w:outlineLvl w:val="0"/>"#,
            "Heading2" => r#"<w:outlineLvl w:val="1"/>"#,
            _ => "",
        };
        write!(out,r#"<w:style w:type="paragraph" {default} w:styleId="{id}"><w:name w:val="{name}"/><w:next w:val="Normal"/><w:qFormat/><w:pPr>{keep}{page}<w:widowControl w:val="0"/><w:wordWrap w:val="1"/><w:snapToGrid w:val="0"/><w:spacing w:before="{before}" w:after="{after}" w:line="{spacing}" w:lineRule="auto"/>{indent}<w:jc w:val="{align}"/>{level}</w:pPr><w:rPr>{PR}{b}<w:color w:val="000000"/><w:sz w:val="{size}"/><w:szCs w:val="{size}"/><w:lang w:val="en-US" w:eastAsia="zh-CN"/></w:rPr></w:style>"#).unwrap();
    }
    out.push_str("</w:styles>");
    out
}
#[cfg(test)]
mod tests {
    #[test]
    fn xml_and_chinese_styles() {
        assert_eq!(super::escape("热&<\"\u{0000}"), "热&amp;&lt;&quot;");
        let xml = super::styles();
        assert!(
            xml.contains("w:firstLineChars=\"200\"")
                && xml.contains("w:line=\"312\"")
                && xml.contains("w:eastAsia=\"宋体\"")
        );
    }
}
