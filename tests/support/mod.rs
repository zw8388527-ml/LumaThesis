use std::io::{self, Read};

// These tests request Connection: close. Decode the HTTP framing before
// treating the payload as text, since a chunk may split a UTF-8 code point.
pub fn response(mut input: impl Read) -> io::Result<(String, String)> {
    let mut wire = Vec::new();
    input.read_to_end(&mut wire)?;
    let start = wire
        .windows(4)
        .position(|b| b == b"\r\n\r\n")
        .ok_or_else(|| io::Error::new(io::ErrorKind::UnexpectedEof, "missing HTTP headers"))?;
    let headers = std::str::from_utf8(&wire[..start]).map_err(io::Error::other)?;
    let body = &wire[start + 4..];
    let chunked = headers
        .lines()
        .filter_map(|l| l.split_once(':'))
        .any(|(k, v)| {
            k.eq_ignore_ascii_case("transfer-encoding") && v.trim().eq_ignore_ascii_case("chunked")
        });
    let payload = if chunked {
        let mut bytes = Vec::new();
        chunked_transfer::Decoder::new(body).read_to_end(&mut bytes)?;
        bytes
    } else {
        body.to_vec()
    };
    Ok((
        headers.to_owned(),
        String::from_utf8(payload).map_err(io::Error::other)?,
    ))
}
