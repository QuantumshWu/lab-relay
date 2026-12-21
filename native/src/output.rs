//! Sanitize user-visible event summaries. Native drivers only select public text,
//! never reasoning, arbitrary stdout payloads, or raw credentials.
use crate::workspace;
pub fn clean(text:&str)->String{
    let page=text.to_ascii_lowercase();
    if (page.contains("<!doctype html")||page.contains("<html"))&&page.contains("error")&&page.contains("</html>"){
        return crate::cli::failure(text)
    }
    // Bounded log summaries are separate from the incremental manuscript.
    text.lines().take(150).map(public_line).collect::<Vec<_>>().join("\n").trim().chars().take(6000).collect()
}

pub(crate) fn public_line(line:&str)->String{
    let blocked=["bearer ","api_key","api-key:","access_token","auth.json","private key","refresh_token",
        "session_token","password=","labrelay_session","sk-proj-","feishu_app_secret","authorization:",
        "https://","http://","app secret","\\users\\","/users/","/home/"];
    let low=line.to_ascii_lowercase();
    if workspace::looks_private(line)||crate::materials::private_identifier(&low)||blocked.iter().any(|s|low.contains(s)) {
        "〔已隐藏可能含授权或身份信息的行〕".to_string()
    }else{line.chars().filter(|c| !c.is_control()||*c=='\t').collect::<String>()}
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn html_error_is_short_and_actionable(){
        let msg=clean("<html><head><title>Error response</title></head><body>Error code: 400</body></html>");
        assert!(msg.contains("400")&&!msg.contains('<'));
    }
    #[test] fn redact_credentials_and_local_paths(){
        let result=clean("检查通过\nBearer test-credential\nhttps://example.org/token\nFEISHU_APP_SECRET=test\nC:\\Users\\owner\\secret\n请下一步");
        assert!(result.contains("检查通过") && result.contains("请下一步"));
        for secret in ["test-credential","example.org","test","owner"]{assert!(!result.contains(secret))}
    }
}
