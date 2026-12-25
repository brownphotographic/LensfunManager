//! A tiny XML tree for the files we convert (Adobe LCP, Lensfun XML).
//! Namespace prefixes are dropped: `stCamera:FocalLength` becomes `FocalLength`.

use quick_xml::{events::BytesStart, events::Event, Reader};
use std::collections::BTreeMap;

#[derive(Debug, Default, Clone)]
pub struct Node {
    pub name: String,
    pub attrs: BTreeMap<String, String>,
    pub children: Vec<Node>,
    pub text: String,
    /// 1-based line of the start tag.
    pub line: usize,
}

fn local(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    s.rsplit(':').next().unwrap_or_default().to_string()
}

fn node_from(e: &BytesStart, line: usize) -> Result<Node, String> {
    let mut n = Node { name: local(e.name().as_ref()), line, ..Default::default() };
    for a in e.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        if a.key.as_ref().starts_with(b"xmlns") {
            continue;
        }
        let v = a.unescape_value().map_err(|e| e.to_string())?.to_string();
        n.attrs.insert(local(a.key.as_ref()), v);
    }
    Ok(n)
}

/// Parses a whole document; the returned node is a synthetic root.
pub fn parse(src: &str) -> Result<Node, String> {
    let mut r = Reader::from_str(src);
    r.config_mut().trim_text(true);
    let line_at = |pos: usize| src.as_bytes()[..pos.min(src.len())].iter().filter(|&&b| b == b'\n').count() + 1;
    let mut stack = vec![Node { name: "#root".into(), ..Default::default() }];
    loop {
        let pos = r.buffer_position() as usize;
        match r.read_event() {
            Ok(Event::Start(e)) => stack.push(node_from(&e, line_at(pos))?),
            Ok(Event::Empty(e)) => {
                let n = node_from(&e, line_at(pos))?;
                stack.last_mut().unwrap().children.push(n);
            }
            Ok(Event::End(_)) => {
                let n = stack.pop().unwrap();
                match stack.last_mut() {
                    Some(p) => p.children.push(n),
                    None => return Err("unbalanced end tag".into()),
                }
            }
            Ok(Event::Text(t)) => {
                let s = t.unescape().map_err(|e| e.to_string())?;
                stack.last_mut().unwrap().text.push_str(&s);
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(format!("line {}: {e}", line_at(r.buffer_position() as usize))),
            _ => {}
        }
    }
    if stack.len() != 1 {
        return Err(format!("unexpected end of file inside <{}>", stack.last().unwrap().name));
    }
    Ok(stack.pop().unwrap())
}

impl Node {
    /// Named values of this element: its attributes, the attributes of a
    /// direct `rdf:Description` child, and the text of leaf children
    /// (both XMP spellings, `a="1"` and `<a>1</a>`). The first one found wins.
    pub fn fields(&self) -> BTreeMap<String, String> {
        let mut m = BTreeMap::new();
        self.collect(&mut m);
        for c in &self.children {
            if c.name == "Description" {
                c.collect(&mut m);
            }
        }
        m
    }

    fn collect(&self, m: &mut BTreeMap<String, String>) {
        for (k, v) in &self.attrs {
            m.entry(k.clone()).or_insert_with(|| v.clone());
        }
        for c in &self.children {
            if c.children.is_empty() && !c.text.trim().is_empty() && c.name != "li" {
                m.entry(c.name.clone()).or_insert_with(|| c.text.trim().to_string());
            }
        }
    }

    /// First descendant (depth-first, not self) with this name.
    pub fn find(&self, name: &str) -> Option<&Node> {
        for c in &self.children {
            if c.name == name {
                return Some(c);
            }
            if let Some(f) = c.find(name) {
                return Some(f);
            }
        }
        None
    }

    pub fn find_all<'a>(&'a self, name: &str, out: &mut Vec<&'a Node>) {
        for c in &self.children {
            if c.name == name {
                out.push(c);
            }
            c.find_all(name, out);
        }
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    pub fn attr_f64(&self, k: &str) -> Option<f64> {
        self.attrs.get(k).and_then(|v| v.trim().parse().ok())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_cover_both_xmp_spellings() {
        let a = parse(r#"<r xmlns:s="x"><s:M s:A="1"><s:B>2</s:B></s:M></r>"#).unwrap();
        let f = a.find("M").unwrap().fields();
        assert_eq!(f["A"], "1");
        assert_eq!(f["B"], "2");
        let b = parse(r#"<r><M><Description A="3"/></M></r>"#).unwrap();
        assert_eq!(b.find("M").unwrap().fields()["A"], "3");
    }
}
