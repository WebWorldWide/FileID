//! Page tree traversal with inherited attributes (ISO 32000-1 section 7.7.3).

use std::collections::HashSet;
use std::rc::Rc;

use crate::doc::Document;
use crate::error::{PdfError, Result};
use crate::object::{Dict, Object};

const MAX_TREE_DEPTH: usize = 32;

/// A leaf of the page tree. The page dictionary and its resources are read from the document when asked for, so a long manual does not keep thousands of parsed dictionaries alive.
#[derive(Debug, Clone, PartialEq)]
pub struct Page {
    node: Object,
    inherited_resources: Option<Rc<Object>>,
    pub media_box: [f64; 4],
    pub rotate: i32,
}

impl Page {
    pub fn dict(&self, doc: &Document) -> Dict {
        doc.resolve_dict(&self.node).unwrap_or_default()
    }

    pub fn resources(&self, doc: &Document) -> Dict {
        let own = self.dict(doc);
        let source = own.get("Resources").or(self.inherited_resources.as_deref());
        source.and_then(|r| doc.resolve_dict(r)).unwrap_or_default()
    }
}

#[derive(Clone, Default)]
struct Inherited {
    resources: Option<Rc<Object>>,
    media_box: Option<Rc<Object>>,
    rotate: Option<Rc<Object>>,
}

pub fn collect(doc: &Document) -> Result<Vec<Page>> {
    let catalog = doc.catalog().ok_or(PdfError::Malformed("no catalog"))?;
    let root = catalog
        .get("Pages")
        .cloned()
        .ok_or(PdfError::Malformed("catalog has no /Pages"))?;
    let mut pages = Vec::new();
    let mut visited = HashSet::new();
    walk(
        doc,
        &root,
        &Inherited::default(),
        0,
        &mut visited,
        &mut pages,
    )?;
    Ok(pages)
}

fn walk(
    doc: &Document,
    node: &Object,
    inherited: &Inherited,
    depth: usize,
    visited: &mut HashSet<u32>,
    pages: &mut Vec<Page>,
) -> Result<()> {
    if depth > MAX_TREE_DEPTH {
        return Err(PdfError::LimitExceeded("page tree depth"));
    }
    if let Object::Ref(num, _) = node
        && !visited.insert(*num)
    {
        return Ok(());
    }
    doc.budget().check_time()?;
    let Some(dict) = doc.resolve_dict_uncached(node) else {
        return Ok(());
    };
    let kids = doc.resolve(dict.get("Kids").unwrap_or(&Object::Null));
    match (kids.as_array(), dict.name("Type")) {
        (Some(kids), _) => {
            let mut here = inherited.clone();
            for (key, slot) in [
                ("Resources", &mut here.resources),
                ("MediaBox", &mut here.media_box),
                ("Rotate", &mut here.rotate),
            ] {
                if let Some(value) = dict.get(key) {
                    *slot = Some(Rc::new(value.clone()));
                }
            }
            for kid in kids {
                walk(doc, kid, &here, depth + 1, visited, pages)?;
            }
            Ok(())
        }
        (None, Some(b"Pages")) => Ok(()),
        (None, _) => {
            if pages.len() >= doc.limits().max_pages {
                return Err(PdfError::LimitExceeded("page count"));
            }
            pages.push(build_page(doc, node, &dict, inherited));
            Ok(())
        }
    }
}

fn build_page(doc: &Document, node: &Object, dict: &Dict, inherited: &Inherited) -> Page {
    let media_box = dict
        .get("MediaBox")
        .or(inherited.media_box.as_deref())
        .and_then(|m| rect(doc, m))
        .unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let rotate = dict
        .get("Rotate")
        .or(inherited.rotate.as_deref())
        .and_then(|r| doc.resolve(r).as_i64())
        .map_or(0, |deg| deg.rem_euclid(360) as i32);
    let node = match node {
        Object::Ref(..) => node.clone(),
        _ => Object::Dict(dict.clone()),
    };
    Page {
        node,
        inherited_resources: inherited.resources.clone(),
        media_box,
        rotate: rotate / 90 * 90,
    }
}

fn rect(doc: &Document, object: &Object) -> Option<[f64; 4]> {
    let resolved = doc.resolve(object);
    let items = resolved.as_array()?;
    if items.len() < 4 {
        return None;
    }
    let mut out = [0.0; 4];
    for (slot, item) in out.iter_mut().zip(items) {
        *slot = doc.resolve(item).as_f64()?;
    }
    Some([
        out[0].min(out[2]),
        out[1].min(out[3]),
        out[0].max(out[2]),
        out[1].max(out[3]),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{PdfBuilder, text_pdf};

    #[test]
    fn leaves_come_out_in_order_with_inherited_attributes() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 100 200] /Rotate 90 >>");
        b.add("<< /Type /Page /Parent 2 0 R >>");
        b.add("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 50 60] /Rotate 0 >>");
        let doc = Document::open(b.classic(cat)).unwrap();
        let pages = doc.page_list().as_ref().unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].media_box, [0.0, 0.0, 100.0, 200.0]);
        assert_eq!(pages[0].rotate, 90);
        assert_eq!(pages[1].media_box, [0.0, 0.0, 50.0, 60.0]);
        assert_eq!(pages[1].rotate, 0);
    }

    #[test]
    fn cycles_in_the_tree_terminate() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        b.add("<< /Type /Pages /Kids [2 0 R 3 0 R] /Count 1 >>");
        b.add("<< /Type /Page >>");
        let doc = Document::open(b.classic(cat)).unwrap();
        assert_eq!(doc.page_count(), Ok(1));
    }

    #[test]
    fn deep_chains_hit_the_depth_limit_not_the_stack() {
        let mut b = PdfBuilder::default();
        let cat = b.add("<< /Type /Catalog /Pages 2 0 R >>");
        for n in 2..200u32 {
            b.add(format!("<< /Type /Pages /Kids [{} 0 R] >>", n + 1));
        }
        b.add("<< /Type /Page >>");
        let doc = Document::open(b.classic(cat)).unwrap();
        assert_eq!(
            doc.page_count(),
            Err(PdfError::LimitExceeded("page tree depth"))
        );
    }

    #[test]
    fn ten_thousand_pages_are_counted_quickly() {
        let texts: Vec<String> = (0..10_000).map(|i| format!("p{i}")).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let started = std::time::Instant::now();
        let doc = Document::open(text_pdf(&refs)).unwrap();
        assert_eq!(doc.page_count(), Ok(10_000));
        assert!(
            started.elapsed().as_secs() < 5,
            "took {:?}",
            started.elapsed()
        );
    }

    #[test]
    fn missing_media_box_defaults_to_letter() {
        let doc = Document::open(text_pdf(&["x"])).unwrap();
        let pages = doc.page_list().as_ref().unwrap();
        assert_eq!(pages[0].media_box, [0.0, 0.0, 612.0, 792.0]);
    }

    #[test]
    fn counting_pages_does_not_keep_their_dictionaries_cached() {
        let texts: Vec<String> = (0..2_000).map(|i| format!("p{i}")).collect();
        let refs: Vec<&str> = texts.iter().map(String::as_str).collect();
        let doc = Document::open(text_pdf(&refs)).unwrap();
        assert_eq!(doc.page_count(), Ok(2_000));
        assert!(
            doc.cached_objects() < 100,
            "{} objects cached",
            doc.cached_objects()
        );
    }
}
