use fileid_audio::Field;

#[global_allocator]
static ALLOC: bench_util::CountingAlloc = bench_util::CountingAlloc;

#[path = "../../../audio_cases.rs"]
mod cases;

fn convert(tags: Vec<fileid_audio::Tag>) -> cases::Tags {
    tags.into_iter()
        .map(|tag| {
            let field = match tag.field {
                Field::Title => "title",
                Field::Artist => "artist",
                Field::AlbumArtist => "album_artist",
                Field::Album => "album",
            };
            (field, tag.value)
        })
        .collect()
}

pub fn read_file(path: &str) -> cases::Tags {
    match std::fs::File::open(path) {
        Ok(file) => convert(fileid_audio::read_tags(file)),
        Err(_) => Vec::new(),
    }
}

pub fn read_slice(_path: &str, bytes: &[u8]) -> cases::Tags {
    convert(fileid_audio::read_tags_from_slice(bytes))
}

fn main() {
    cases::main("in-house");
}
