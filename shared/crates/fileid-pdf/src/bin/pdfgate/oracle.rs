//! Black-box comparisons: poppler's `pdfinfo` and `pdftotext`, and process memory via `/usr/bin/time -l`.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

pub struct Oracle {
    pub page1_images: Vec<(usize, usize)>,
    pub pages: Option<usize>,
    pub text: Option<String>,
    pub text_time: Duration,
}

pub fn run(path: &Path) -> Oracle {
    let pages = Command::new("pdfinfo")
        .arg(path)
        .output()
        .ok()
        .and_then(|out| {
            String::from_utf8_lossy(&out.stdout)
                .lines()
                .find_map(|l| l.strip_prefix("Pages:").and_then(|v| v.trim().parse().ok()))
        });
    let page1_images = Command::new("pdfimages")
        .args(["-list", "-f", "1", "-l", "1"])
        .arg(path)
        .output()
        .map(|out| parse_image_list(&String::from_utf8_lossy(&out.stdout)))
        .unwrap_or_default();
    let started = Instant::now();
    let text = Command::new("pdftotext")
        .args(["-enc", "UTF-8", "-q"])
        .arg(path)
        .arg("-")
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    Oracle {
        page1_images,
        pages,
        text,
        text_time: started.elapsed(),
    }
}

/// Width and height of each row of `pdfimages -list`, skipping the two header lines.
fn parse_image_list(listing: &str) -> Vec<(usize, usize)> {
    listing
        .lines()
        .skip(2)
        .filter_map(|line| {
            let mut columns = line.split_whitespace().skip(3);
            Some((columns.next()?.parse().ok()?, columns.next()?.parse().ok()?))
        })
        .collect()
}

/// Peak resident set size in bytes of `exe --one <path>`, measured by the OS.
pub fn peak_rss(exe: &Path, path: &Path) -> Option<u64> {
    let out = Command::new("/usr/bin/time")
        .arg("-l")
        .arg(exe)
        .arg("--one")
        .arg(path)
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stderr)
        .lines()
        .find_map(|line| {
            let line = line.trim();
            line.strip_suffix("maximum resident set size")
                .and_then(|n| n.trim().parse().ok())
        })
}

#[cfg(test)]
mod tests {
    use super::parse_image_list;

    #[test]
    fn image_list_rows_give_dimensions() {
        let listing = "page   num  type   width height color comp bpc  enc interp  object ID x-ppi y-ppi size ratio\n-----\n   1     0 image    2480  3508  gray    1   8  image  no        12  0   300   300  100K  1%\n";
        assert_eq!(parse_image_list(listing), vec![(2480, 3508)]);
        assert!(parse_image_list("").is_empty());
    }

    #[test]
    fn peak_rss_line_parses() {
        let line = "  12345678  maximum resident set size";
        let parsed: Option<u64> = line
            .trim()
            .strip_suffix("maximum resident set size")
            .and_then(|n| n.trim().parse().ok());
        assert_eq!(parsed, Some(12_345_678));
    }
}
