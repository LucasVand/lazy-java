use std::path;
use std::path::Path;

use log::{debug, warn};
use walkdir::WalkDir;

pub fn join_directory(path: &Path, separator: char) -> String {
    let mut des = String::new();

    let mut first = true;
    for entry in WalkDir::new(path).into_iter() {
        if let Ok(f) = entry
            && f.file_type().is_file()
            && let Ok(ab) = path::absolute(f.path())
        {
            if let Some(valid_str) = ab.to_str() {
                if !first {
                    des.push(separator);
                }
                des.push_str(valid_str);
                first = false
            } else {
                warn!("Directory is not valid UTF-8 skipping, {}", ab.display())
            }
        }
    }
    debug!("Des Result: {:#?}", des);
    des
}
