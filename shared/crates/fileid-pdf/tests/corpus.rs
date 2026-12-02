//! Compares extracted text with the generator's ground truth when `FILEID_PDF_CORPUS` points at a
//! corpus built by `tools/make_corpus.py`. Without the variable the test passes without checking.

use fileid_pdf::{Document, PdfError};

fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn synthetic_corpus_matches_ground_truth() {
    let Ok(root) = std::env::var("FILEID_PDF_CORPUS") else {
        return;
    };
    let mut checked = 0;
    let mut paths: Vec<_> = std::fs::read_dir(format!("{root}/synthetic"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    paths.sort();
    for path in paths
        .iter()
        .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
    {
        let truth = std::fs::read_to_string(path.with_extension("txt")).unwrap();
        let opened = Document::open(std::fs::read(path).unwrap());
        match truth.trim() {
            "#ENCRYPTED" => assert_eq!(opened.err(), Some(PdfError::Encrypted), "{path:?}"),
            "#NOTEXT" => assert_eq!(
                opened.unwrap().text(1 << 20).unwrap().trim(),
                "",
                "{path:?}"
            ),
            expected => {
                let got = opened.unwrap().text(1 << 22).unwrap();
                assert_eq!(collapse(&got), collapse(expected), "{path:?}");
            }
        }
        checked += 1;
    }
    assert!(checked >= 150, "only {checked} synthetic files found");
}
