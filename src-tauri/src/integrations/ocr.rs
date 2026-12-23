//! Reads text from photos and scans, fully offline.
//! Uses the OCR engine built into Windows 10 and 11 (Windows.Media.Ocr).
//! See DECISIONS for why this replaces Tesseract.

use chrono::NaiveDate;

/// Image types the engine can read. PDFs are not supported yet.
pub const IMAGE_EXT: [&str; 7] = ["png", "jpg", "jpeg", "bmp", "gif", "tif", "tiff"];

pub fn is_image(path: &str) -> bool {
    std::path::Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .is_some_and(|e| IMAGE_EXT.contains(&e.as_str()))
}

/// Text in the image, or a short reason it couldn't be read.
#[cfg(windows)]
pub fn read_image(path: &str) -> Result<String, String> {
    use windows::core::HSTRING;
    use windows::Graphics::Imaging::{BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::{FileAccessMode, StorageFile};

    if !is_image(path) {
        return Err("Only photos and scans (PNG, JPG, BMP, GIF, TIFF) can be read.".into());
    }
    // WinRT needs the thread set up. "Already set up" is fine.
    unsafe {
        let _ = windows::Win32::System::WinRT::RoInitialize(windows::Win32::System::WinRT::RO_INIT_MULTITHREADED);
    }
    let fail = |_: windows::core::Error| "Could not read text from that file.".to_string();
    let full = std::fs::canonicalize(path).map_err(|_| "Could not find that file.".to_string())?;
    let full = full.to_string_lossy().trim_start_matches(r"\\?\").to_string();
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(full)).and_then(|a| a.join()).map_err(fail)?;
    let stream = file.OpenAsync(FileAccessMode::Read).and_then(|a| a.join()).map_err(fail)?;
    let decoder = BitmapDecoder::CreateAsync(&stream).and_then(|a| a.join()).map_err(fail)?;
    let max = OcrEngine::MaxImageDimension().unwrap_or(10000);
    if decoder.PixelWidth().unwrap_or(0) > max || decoder.PixelHeight().unwrap_or(0) > max {
        return Err(format!("That image is too big to read (over {max} pixels on a side)."));
    }
    let bitmap = decoder
        .GetSoftwareBitmapConvertedAsync(BitmapPixelFormat::Bgra8, BitmapAlphaMode::Premultiplied)
        .and_then(|a| a.join())
        .map_err(fail)?;
    let engine = OcrEngine::TryCreateFromUserProfileLanguages()
        .map_err(|_| "Windows has no text reader for your language. Add English in Settings, Time and language.".to_string())?;
    let result = engine.RecognizeAsync(&bitmap).and_then(|a| a.join()).map_err(fail)?;
    // One line per OCR line keeps receipts readable.
    let lines = result.Lines().map_err(fail)?;
    let mut out = Vec::new();
    for line in lines {
        if let Ok(t) = line.Text() {
            out.push(t.to_string_lossy());
        }
    }
    Ok(out.join("\n"))
}

#[cfg(not(windows))]
pub fn read_image(path: &str) -> Result<String, String> {
    if !is_image(path) {
        return Err("Only photos and scans (PNG, JPG, BMP, GIF, TIFF) can be read.".into());
    }
    Err("Reading text works on Windows only.".into())
}

/// What a receipt seems to say. You confirm before anything is saved.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct ReceiptGuess {
    pub store: Option<String>,
    pub total_cents: Option<i64>,
    pub bought_on: Option<String>,
}

/// Money amounts on a line, like 12.99 or $1,234.50, in cents.
fn amounts(line: &str) -> Vec<i64> {
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i].is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == ',') {
                i += 1;
            }
            if chars.get(i) == Some(&'.') && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit()) && chars.get(i + 2).is_some_and(|c| c.is_ascii_digit()) {
                let whole: String = chars[start..i].iter().filter(|c| **c != ',').collect();
                let frac: String = chars[i + 1..i + 3].iter().collect();
                if let (Ok(w), Ok(f)) = (whole.parse::<i64>(), frac.parse::<i64>()) {
                    out.push(w * 100 + f);
                }
                i += 3;
                continue;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Store from the first line with letters, total from a "total" line
/// (not subtotal), or else the largest amount. Date: the first date found.
pub fn guess_receipt(text: &str, today: NaiveDate) -> ReceiptGuess {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let store = lines
        .iter()
        .find(|l| l.chars().filter(|c| c.is_alphabetic()).count() >= 3)
        .map(|l| l.chars().take(60).collect::<String>());
    let total = lines
        .iter()
        .filter(|l| {
            let low = l.to_lowercase();
            low.contains("total") && !low.contains("subtotal") && !low.contains("sub total")
        })
        .filter_map(|l| amounts(l).last().copied())
        .next_back()
        .or_else(|| lines.iter().flat_map(|l| amounts(l)).max());
    // Receipts are in the past, so a date with no year is the last one on or before today.
    let bought_on = crate::modules::email::find_date(text, today - chrono::Duration::days(366))
        .filter(|d| *d <= today)
        .map(|d| d.format("%Y-%m-%d").to_string());
    ReceiptGuess { store, total_cents: total, bought_on }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_receipt() {
        let t = "FRED MEYER #12\n1000 E Northern Lights Blvd\n12/18/2026 14:02\nMILK 4.29\nSNOW SHOVEL 34.99\nSUBTOTAL 39.28\nTAX 0.00\nTOTAL 39.28\nVISA 39.28";
        let g = guess_receipt(t, NaiveDate::from_ymd_opt(2026, 12, 23).unwrap());
        assert_eq!(g.store.as_deref(), Some("FRED MEYER #12"));
        assert_eq!(g.total_cents, Some(3928));
        assert_eq!(g.bought_on.as_deref(), Some("2026-12-18"));
    }

    #[test]
    fn falls_back_to_largest_amount() {
        let g = guess_receipt("Shop\n$1,204.50\n3.00", NaiveDate::from_ymd_opt(2026, 12, 23).unwrap());
        assert_eq!(g.total_cents, Some(120450));
        assert_eq!(g.bought_on, None);
    }

    #[test]
    fn images_only() {
        assert!(is_image("C:/a/b.JPG"));
        assert!(!is_image("C:/a/b.pdf"));
        assert!(read_image("C:/a/b.pdf").is_err());
    }

    /// Runs the real Windows engine on a small test image (Windows CI only).
    /// A machine with no OCR language installed reports that instead.
    #[cfg(windows)]
    #[test]
    fn windows_reads_the_test_image() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/receipt.png");
        match read_image(path) {
            Ok(text) => {
                let g = guess_receipt(&text, NaiveDate::from_ymd_opt(2026, 12, 23).unwrap());
                assert_eq!(g.total_cents, Some(3928), "read: {text}");
            }
            Err(e) => assert!(e.contains("no text reader"), "{e}"),
        }
    }
}
