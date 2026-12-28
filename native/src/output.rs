//! What a program says, for the window: without control characters, and not without end.
pub fn clean(text:&str)->String{
    let page=text.to_ascii_lowercase();
    if (page.contains("<!doctype html")||page.contains("<html"))&&page.contains("error")&&page.contains("</html>"){
        return crate::cli::failure(text)
    }
    text.lines().take(150).map(line).collect::<Vec<_>>().join("\n").trim().chars().take(6000).collect()
}
pub(crate) fn line(text:&str)->String{text.chars().filter(|c|!c.is_control()||*c=='\t').collect()}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn html_error_is_short_and_actionable(){
        let msg=clean("<html><head><title>Error response</title></head><body>Error code: 400</body></html>");
        assert!(msg.contains("400")&&!msg.contains('<'));
    }
    #[test]fn everything_else_is_shown_as_it_is(){
        let text="检查通过\nhttps://example.org/token\nC:\\Users\\owner\\notes.md\n请下一步";
        assert_eq!(clean(text),text);
        assert_eq!(clean("\u{1b}[31m红\u{1b}[0m"),"[31m红[0m");
    }
}
