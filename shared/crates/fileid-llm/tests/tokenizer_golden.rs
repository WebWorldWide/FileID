// SPDX-License-Identifier: Apache-2.0
use fileid_llm::tokenizer::pretokenize;

fn unhex(s: &str) -> String {
    let bytes: Vec<u8> = (0..s.len() / 2)
        .map(|i| u8::from_str_radix(&s[2 * i..2 * i + 2], 16).unwrap())
        .collect();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn pretokenizer_matches_the_reference_regex_on_every_golden_case() {
    let golden = include_str!("golden/pretokenize.tsv");
    let mut cases = 0;
    for line in golden.lines() {
        let (text, pieces) = line.split_once('\t').unwrap();
        let text = unhex(text);
        let want: Vec<String> = pieces
            .split(',')
            .filter(|p| !p.is_empty())
            .map(unhex)
            .collect();
        assert_eq!(pretokenize(&text), want, "text {text:?}");
        cases += 1;
    }
    assert!(cases >= 200, "only {cases} golden cases");
}

#[test]
fn token_ids_match_the_reference_when_a_converted_model_is_available() {
    let Some(path) = std::env::var_os("FILEID_LLM_GGUF") else {
        eprintln!("skipped: set FILEID_LLM_GGUF to a converted Qwen3 GGUF");
        return;
    };
    let file = std::fs::File::open(path).unwrap();
    let len = file.metadata().unwrap().len();
    let gguf = fileid_llm::gguf::Gguf::read(std::io::BufReader::new(file), len).unwrap();
    let tokenizer = fileid_llm::tokenizer::Tokenizer::from_gguf(&gguf).unwrap();
    let mut cases = 0;
    for line in include_str!("golden/ids.tsv").lines() {
        let (text, ids) = line.split_once('\t').unwrap();
        let text = unhex(text);
        let want: Vec<u32> = ids
            .split(' ')
            .filter(|i| !i.is_empty())
            .map(|i| i.parse().unwrap())
            .collect();
        let got = tokenizer.encode(&text);
        assert_eq!(got, want, "text {text:?}");
        assert_eq!(tokenizer.decode(&got), text);
        cases += 1;
    }
    assert!(cases >= 200);
}
