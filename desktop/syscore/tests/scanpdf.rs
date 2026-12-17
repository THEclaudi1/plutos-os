use pikko_syscore::scanpdf::jpeg_to_pdf;

fn fake_jpeg() -> Vec<u8> {
    let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0];
    v.extend((0..300u32).map(|i| (i % 251) as u8));
    v.extend([0xFF, 0xD9]);
    v
}

fn has(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[test]
fn pdf_starts_with_header_and_ends_with_eof() {
    let j = fake_jpeg();
    let p = jpeg_to_pdf(&j, 100, 200, 72);
    assert!(p.starts_with(b"%PDF-1."));
    assert!(p.ends_with(b"%%EOF\n"));
    assert!(has(&p, b"/Filter /DCTDecode"));
    assert!(has(&p, &j));
    assert!(has(&p, b"/Width 100"));
    assert!(has(&p, b"/Height 200"));
    // startxref points at the xref table
    let s = String::from_utf8_lossy(&p).to_string();
    let n: usize = s
        .rsplit("startxref\n")
        .next()
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(&p[n..n + 4], b"xref");
}

#[test]
fn pdf_page_size_for_300dpi_a4_scan() {
    let p = jpeg_to_pdf(&fake_jpeg(), 2480, 3508, 300);
    assert!(has(&p, b"/MediaBox [0 0 595.2 841.92]"));
}
