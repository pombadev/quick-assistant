//! Turns speech into text, on this computer.
use crate::{data_folder, speech};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use telmo::model::ModelType;
use telmo::pack::{self, FileSink};
use telmo::{Model, Options, SpecialWords};

const MODEL: &str = "granite.pack";
/// With more, it is hardly faster but much more work.
const THREADS: usize = 8;

pub fn is_installed() -> bool {
    model().exists()
}

fn model() -> PathBuf {
    data_folder().join("hearing").join(MODEL)
}

/// The words in a recording. This name is more likely to be heard right.
pub fn words(sound: &[i16], name: Option<&str>) -> Result<String, String> {
    let words = unless_it_breaks(|| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        let options = Options {
            threads: threads.min(THREADS),
            ..Options::default()
        };
        let sound: Vec<f32> = sound.iter().map(|one| f32::from(*one) / 32768.0).collect();
        let mut likely = SpecialWords::new();
        if let Some(name) = name {
            // A name it cannot use changes nothing.
            let _ = likely.add(name);
        }
        Model::load(&model(), &options)?.transcribe_biased(&sound, &likely)
    });
    speech::give_memory_back();
    words
        .map(|words| words.text.trim().to_owned())
        .map_err(|problem| format!("I could not turn that into words: {problem}"))
}

/// Makes the downloaded files in this folder ready for use.
pub fn install(downloaded: &Path) -> Result<(), String> {
    let model = model();
    let folder = model.parent().unwrap_or(&model);
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let done = unless_it_breaks(|| {
        let precision = ModelType::Granite.recommended_precision();
        let about = pack::metadata_for(downloaded, precision);
        let mut made = FileSink::create(&model, ModelType::Granite.pack_model(), about)?;
        ModelType::Granite.convert_path(downloaded, precision, &mut made)?;
        made.finish()
    });
    speech::give_memory_back();
    done
}

/// Nobody would hear of it if the thread just ended.
fn unless_it_breaks<T>(work: impl FnOnce() -> telmo::error::Result<T>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(work)) {
        Ok(done) => done.map_err(|error| error.to_string()),
        Err(_) => Err("something broke".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes down recordings (16 kHz, one channel, no header), without and with a name made likelier:
    /// `NAME=Luna RECORDINGS="a.s16 b.s16" cargo test --release write_down -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn write_down() {
        let name = std::env::var("NAME").unwrap();
        for file in std::env::var("RECORDINGS").unwrap().split_whitespace() {
            let bytes = std::fs::read(file).unwrap();
            let sound = bytes.as_chunks::<2>().0.iter();
            let sound: Vec<i16> = sound.map(|b| i16::from_le_bytes(*b)).collect();
            let plain = words(&sound, None).unwrap();
            let with_name = words(&sound, Some(&name)).unwrap();
            println!("{file}|{plain}|{with_name}");
        }
    }
}
