/// The secret is not echoed back by a stub that reads the request.
#[tokio::test]
async fn t22_the_token_request_is_basic_auth_with_the_grant_in_the_form() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let url = format!(
        "http://{}/v1/auth/token",
        listener.local_addr().expect("address")
    );
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.expect("accept");
        let mut request = vec![0; 4096];
        let n = stream.read(&mut request).await.expect("read");
        let body = r#"{"access_token":"tok","token_type":"Bearer","expires_in":900}"#;
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(answer.as_bytes()).await.expect("write");
        String::from_utf8_lossy(&request[..n]).into_owned()
    });
    let token = zuis_api::Client::fetch_token(&url, "a b", "x:y")
        .await
        .expect("token");
    assert_eq!(token, "tok");
    let request = server.await.expect("join");
    assert!(request.starts_with("POST /v1/auth/token "), "{request}");
    // base64 of `a+b:x%3Ay`: name and secret are form-encoded, then joined.
    assert!(request.contains("Basic YStiOnglM0F5"), "{request}");
    assert!(
        request.contains("application/x-www-form-urlencoded"),
        "{request}"
    );
    assert!(
        request.ends_with("grant_type=client_credentials"),
        "{request}"
    );
}
