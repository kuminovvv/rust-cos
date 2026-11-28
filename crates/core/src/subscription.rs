//! Sign in with ChatGPT: public OAuth client and subscription-authorized Responses.
//! No browser cookies, Codex credentials, private endpoints or API-key fallback.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use jsonwebtoken::{decode, decode_header, jwk::JwkSet, Algorithm, DecodingKey, Validation};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use url::Url;
use uuid::Uuid;

use crate::provider::{Event, Run};
const ISSUER: &str = "https://auth.openai.com";
const AUTHORIZE: &str = "https://auth.openai.com/api/accounts/authorize";
const TOKEN: &str = "https://auth.openai.com/api/accounts/oauth/token";
const JWKS: &str = "https://auth.openai.com/.well-known/jwks.json";
const RESOURCE: &str = "https://api.openai.com/v1";
const SCOPES: &str =
    "openid profile email offline_access resource.invoke chatgpt.tokens.use.direct";
const PLAN_SCOPE: &str = "chatgpt.tokens.use.direct";
const MAX_JSON: u64 = 4 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct AccountInfo {
    pub id: String,
    pub label: String,
    pub permitted: bool,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanModel {
    pub slug: String,
    pub name: String,
}
// Deliberately no Debug implementation for any credential-bearing type.
#[derive(Serialize, Deserialize, Clone)]
struct Credentials {
    access_token: String,
    refresh_token: Option<String>,
    id_token: String,
    scope: String,
    expires_at: u64,
}
#[derive(Serialize, Deserialize, Clone)]
struct Account {
    client_id: String,
    subject: String,
    email: Option<String>,
    credentials: Option<Credentials>,
}
impl Account {
    fn info(&self) -> AccountInfo {
        let suffix = self
            .client_id
            .chars()
            .rev()
            .take(6)
            .collect::<String>()
            .chars()
            .rev()
            .collect::<String>();
        AccountInfo {
            id: self.client_id.clone(),
            label: format!(
                "{} · {}",
                self.email.as_deref().unwrap_or("ChatGPT"),
                suffix
            ),
            permitted: self
                .credentials
                .as_ref()
                .is_some_and(|c| permits(&c.scope) && !c.access_token.is_empty()),
        }
    }
}
#[derive(Serialize, Deserialize)]
struct Data {
    host_id: String,
    accounts: Vec<Account>,
}
struct Vault {
    file: PathBuf,
    data: Data,
    // Exclusive lock prevents concurrent instances rotating the same refresh token.
    _lock: File,
}
#[derive(Clone)]
pub struct Subscription(Arc<Mutex<Vault>>);

#[cfg(windows)]
fn protect(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
        },
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| "Хранилище слишком большое")?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // DPAPI uses the current Windows user's protection, never machine-wide protection.
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 || output.pbData.is_null() {
        return Err("Windows не смог защитить или открыть хранилище подписки".into());
    }
    let result = unsafe {
        let bytes = std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize);
        let result = bytes.to_vec();
        if !encrypt {
            bytes.fill(0);
        }
        LocalFree(output.pbData.cast());
        result
    };
    Ok(result)
}
#[cfg(not(windows))]
fn protect(_: &[u8], _: bool) -> Result<Vec<u8>, String> {
    Err("Защищённое хранилище подписки пока доступно только на Windows".into())
}
impl Vault {
    fn save(&self) -> Result<(), String> {
        let mut plain =
            serde_json::to_vec(&self.data).map_err(|_| "Ошибка сериализации хранилища")?;
        let result = protect(&plain, true);
        plain.fill(0);
        let encrypted = result?;
        let mut temp = tempfile::NamedTempFile::new_in(
            self.file.parent().ok_or("Некорректный путь хранилища")?,
        )
        .map_err(|_| "Не удалось создать защищённый файл")?;
        temp.write_all(&encrypted)
            .and_then(|_| temp.as_file().sync_all())
            .map_err(|_| "Не удалось записать защищённый файл")?;
        temp.persist(&self.file)
            .map_err(|_| "Не удалось заменить защищённый файл")?;
        Ok(())
    }
}
fn permits(scope: &str) -> bool {
    scope.split_whitespace().any(|s| s == PLAN_SCOPE)
        && scope.split_whitespace().any(|s| s == "resource.invoke")
}
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn random_value() -> String {
    format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
}
fn valid_client_id(id: &str) -> bool {
    id.starts_with("oaiapp_")
        && id.len() > 7
        && id.len() < 200
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
}
fn http() -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Не удалось настроить HTTPS".into())
}
fn read_json(response: reqwest::blocking::Response) -> Result<Value, String> {
    let mut data = Vec::new();
    response
        .take(MAX_JSON + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Не удалось получить ответ OpenAI")?;
    if data.len() as u64 > MAX_JSON {
        return Err("Слишком большой ответ OpenAI".into());
    }
    serde_json::from_slice(&data).map_err(|_| "Некорректный ответ OpenAI".into())
}
fn request_json(response: reqwest::blocking::Response) -> Result<Value, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(status_message(status.as_u16()));
    }
    read_json(response)
}
fn status_message(status: u16) -> String {
    match status {
        401 => "Авторизация истекла или отозвана. Войдите в тот же аккаунт снова.".into(),
        403 => "Подписка или модель недоступна для этого подключения.".into(),
        429 => "Достигнут лимит подписки или запросов. Проверьте Usage в ChatGPT.".into(),
        _ => format!("OpenAI вернул HTTP {status}. Запрос не повторялся автоматически."),
    }
}
fn verify_identity(
    client: &reqwest::blocking::Client,
    token: &str,
    client_id: &str,
    nonce: Option<&str>,
) -> Result<Value, String> {
    let header = decode_header(token).map_err(|_| "Некорректный ID-токен")?;
    if header.alg != Algorithm::RS256 {
        return Err("Неподдерживаемый алгоритм подписи ID-токена".into());
    }
    let kid = header.kid.ok_or("ID-токен без идентификатора ключа")?;
    let keys: JwkSet = serde_json::from_value(request_json(
        client
            .get(JWKS)
            .send()
            .map_err(|_| "Не удалось получить ключи OpenAI")?,
    )?)
    .map_err(|_| "Некорректные ключи OpenAI")?;
    let jwk = keys.find(&kid).ok_or("Ключ подписи OpenAI не найден")?;
    let key = DecodingKey::from_jwk(jwk).map_err(|_| "Некорректный ключ подписи")?;
    let mut validation = Validation::new(Algorithm::RS256);
    validation.set_issuer(&[ISSUER]);
    validation.set_audience(&[client_id]);
    validation.set_required_spec_claims(&["sub", "exp", "iss", "aud"]);
    validation.leeway = 5;
    validation.validate_nbf = true;
    let claims = decode::<Value>(token, &key, &validation)
        .map_err(|_| "Не удалось проверить подпись и идентичность ChatGPT")?
        .claims;
    if claims["sub"].as_str().is_none_or(str::is_empty)
        || claims["iat"].as_u64().is_none_or(|iat| iat > now() + 5)
        || nonce.is_some_and(|n| claims["nonce"].as_str() != Some(n))
    {
        return Err("ID-токен не соответствует запросу авторизации".into());
    }
    Ok(claims)
}
fn credentials(response: &Value, id_token: String) -> Result<Credentials, String> {
    let scope = response["scope"].as_str().unwrap_or("").to_owned();
    let access_token = response["access_token"].as_str().unwrap_or("").to_owned();
    if permits(&scope)
        && (access_token.is_empty()
            || !response["token_type"]
                .as_str()
                .is_some_and(|t| t.eq_ignore_ascii_case("bearer")))
    {
        return Err("Подписка разрешена, но OpenAI не выдал действительный тип доступа".into());
    }
    let expires_in = response["expires_in"].as_u64().unwrap_or(0);
    if permits(&scope) && expires_in == 0 {
        return Err("Не указан срок действия доступа".into());
    }
    Ok(Credentials {
        access_token,
        refresh_token: response["refresh_token"]
            .as_str()
            .filter(|t| !t.is_empty())
            .map(str::to_owned),
        id_token,
        scope,
        expires_at: now().saturating_add(expires_in),
    })
}

pub struct SignIn {
    pub authorization_url: String,
    listener: TcpListener,
    redirect: String,
    verifier: String,
    state: String,
    nonce: String,
    existing_id: Option<String>,
    existing_subject: Option<String>,
}
struct Callback {
    code: String,
    client_id: String,
}
fn callback(
    request: &str,
    state: &str,
    existing: Option<&str>,
) -> Result<Option<Callback>, String> {
    let mut fields = request.split_ascii_whitespace();
    if fields.next() != Some("GET") {
        return Ok(None);
    }
    let Some(target) = fields.next() else {
        return Ok(None);
    };
    if !target.starts_with("/auth/callback?") {
        return Ok(None);
    }
    let parsed = Url::parse(&format!("http://127.0.0.1{target}"))
        .map_err(|_| "Некорректный OAuth callback")?;
    if parsed.path() != "/auth/callback" || parsed.fragment().is_some() {
        return Ok(None);
    }
    let mut query = HashMap::new();
    for (key, value) in parsed.query_pairs() {
        if query.insert(key.into_owned(), value.into_owned()).is_some() {
            return Ok(None);
        }
    }
    if query.get("state").map(String::as_str) != Some(state) {
        return Ok(None);
    }
    if query.contains_key("error") {
        return Err("Вход или разрешение использования подписки не подтверждены".into());
    }
    let code = query
        .remove("code")
        .filter(|s| !s.is_empty())
        .ok_or("OpenAI не вернул код авторизации")?;
    let supplied = query.remove("client_id");
    let client_id = match existing {
        Some(id) if supplied.as_deref().is_none_or(|s| s == id) => id.to_owned(),
        Some(_) => return Err("Возвращён другой идентификатор регистрации".into()),
        None => supplied.ok_or("OpenAI не вернул идентификатор регистрации")?,
    };
    if !valid_client_id(&client_id) {
        return Err("Некорректный идентификатор регистрации".into());
    }
    Ok(Some(Callback { code, client_id }))
}
fn browser_reply(mut stream: TcpStream, ok: bool) {
    let body = if ok {
        "Authorization received. Return to Rust CoS to see the result."
    } else {
        "This sign-in request was not accepted."
    };
    let _ = write!(stream, "HTTP/1.1 {}\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{}", if ok { "200 OK" } else { "400 Bad Request" }, body.len(), body);
}
impl SignIn {
    fn wait(&self, cancel: &AtomicBool) -> Result<Callback, String> {
        let deadline = Instant::now() + Duration::from_secs(300);
        while Instant::now() < deadline && !cancel.load(Ordering::Relaxed) {
            match self.listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    let mut request = String::new();
                    // Bounded request line; ignore unrelated loopback traffic.
                    let read = BufReader::new(&mut stream)
                        .take(16 * 1024)
                        .read_line(&mut request);
                    if read.is_err() || !request.ends_with('\n') {
                        browser_reply(stream, false);
                        continue;
                    }
                    match callback(&request, &self.state, self.existing_id.as_deref()) {
                        Ok(Some(value)) => {
                            browser_reply(stream, true);
                            return Ok(value);
                        }
                        Ok(None) => browser_reply(stream, false),
                        Err(e) => {
                            browser_reply(stream, false);
                            return Err(e);
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(50))
                }
                Err(_) => return Err("Ошибка локального OAuth callback".into()),
            }
        }
        Err(if cancel.load(Ordering::Relaxed) {
            "Вход отменён"
        } else {
            "Время ожидания входа истекло"
        }
        .into())
    }
}

impl Subscription {
    pub fn open(root: &Path) -> Result<Self, String> {
        fs::create_dir_all(root).map_err(|_| "Не удалось создать хранилище подписки")?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join("session.lock"))
            .map_err(|_| "Не удалось открыть блокировку подписки")?;
        lock.try_lock()
            .map_err(|_| "Подписка открыта в другом экземпляре Rust CoS")?;
        let file = root.join("accounts.dpapi");
        let data = if file.exists() {
            let mut plain = protect(
                &fs::read(&file).map_err(|_| "Не удалось прочитать хранилище подписки")?,
                false,
            )?;
            let result =
                serde_json::from_slice(&plain).map_err(|_| "Повреждённое хранилище подписки");
            plain.fill(0);
            result?
        } else {
            Data {
                host_id: format!("urn:uuid:{}", Uuid::new_v4()),
                accounts: Vec::new(),
            }
        };
        let vault = Vault {
            file,
            data,
            _lock: lock,
        };
        if !vault.file.exists() {
            vault.save()?;
        }
        Ok(Self(Arc::new(Mutex::new(vault))))
    }
    pub fn accounts(&self) -> Result<Vec<AccountInfo>, String> {
        let vault = self.0.lock().map_err(|_| "Хранилище подписки недоступно")?;
        Ok(vault.data.accounts.iter().map(Account::info).collect())
    }
    pub fn begin_sign_in(&self, account: Option<&str>) -> Result<SignIn, String> {
        let vault = self.0.lock().map_err(|_| "Хранилище подписки недоступно")?;
        let existing = match account {
            Some(id) => Some(
                vault
                    .data
                    .accounts
                    .iter()
                    .find(|a| a.client_id == id)
                    .ok_or("Регистрация аккаунта не найдена")?,
            ),
            None => None,
        };
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .map_err(|_| "Не удалось открыть локальный OAuth callback")?;
        listener
            .set_nonblocking(true)
            .map_err(|_| "Не удалось настроить OAuth callback")?;
        let redirect = format!(
            "http://127.0.0.1:{}/auth/callback",
            listener
                .local_addr()
                .map_err(|_| "Нет адреса OAuth callback")?
                .port()
        );
        let verifier = random_value();
        let state = random_value();
        let nonce = random_value();
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let mut url = Url::parse(AUTHORIZE).map_err(|_| "Некорректный адрес входа")?;
        url.query_pairs_mut().extend_pairs([
            (
                "client_id",
                existing.map_or("dynamic_agent_client", |a| a.client_id.as_str()),
            ),
            ("ext_agent_host_id", vault.data.host_id.as_str()),
            ("response_type", "code"),
            ("redirect_uri", redirect.as_str()),
            ("scope", SCOPES),
            ("resource", RESOURCE),
            ("state", state.as_str()),
            ("nonce", nonce.as_str()),
            ("code_challenge_method", "S256"),
            ("code_challenge", challenge.as_str()),
        ]);
        if existing.is_none() {
            url.query_pairs_mut()
                .append_pair("agent_name_hint", "Rust CoS");
        }
        // Login hints are optional. Do not place a retained ID token into a browser URL.
        if let Some(email) = existing.and_then(|a| a.email.as_deref()) {
            url.query_pairs_mut().append_pair("login_hint", email);
        }
        Ok(SignIn {
            authorization_url: url.into(),
            listener,
            redirect,
            verifier,
            state,
            nonce,
            existing_id: existing.map(|a| a.client_id.clone()),
            existing_subject: existing.map(|a| a.subject.clone()),
        })
    }
    pub fn finish_sign_in(
        &self,
        sign_in: SignIn,
        cancel: &AtomicBool,
    ) -> Result<AccountInfo, String> {
        let callback = sign_in.wait(cancel)?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Вход отменён".into());
        }
        let http = http()?;
        let response = request_json(
            http.post(TOKEN)
                .form(&[
                    ("grant_type", "authorization_code"),
                    ("client_id", callback.client_id.as_str()),
                    ("code", callback.code.as_str()),
                    ("code_verifier", sign_in.verifier.as_str()),
                    ("redirect_uri", sign_in.redirect.as_str()),
                    ("resource", RESOURCE),
                ])
                .send()
                .map_err(|_| "Не удалось завершить вход через OpenAI")?,
        )?;
        let id_token = response["id_token"]
            .as_str()
            .ok_or("OpenAI не вернул ID-токен")?;
        let claims = verify_identity(&http, id_token, &callback.client_id, Some(&sign_in.nonce))?;
        let subject = claims["sub"]
            .as_str()
            .ok_or("Нет идентификатора аккаунта")?
            .to_owned();
        if sign_in
            .existing_subject
            .as_ref()
            .is_some_and(|s| s != &subject)
        {
            return Err("Вход выполнен не в выбранный аккаунт".into());
        }
        let creds = credentials(&response, id_token.to_owned())?;
        let account = Account {
            client_id: callback.client_id,
            subject,
            email: claims["email"]
                .as_str()
                .filter(|_| claims["email_verified"] == true)
                .map(str::to_owned),
            credentials: Some(creds),
        };
        let info = account.info();
        let mut vault = self.0.lock().map_err(|_| "Хранилище подписки недоступно")?;
        if cancel.load(Ordering::Relaxed) {
            return Err("Вход отменён. При необходимости отключите разрешение Rust CoS в настройках ChatGPT.".into());
        }
        let mut old = vault.data.accounts.clone();
        if let Some(previous) = vault
            .data
            .accounts
            .iter_mut()
            .find(|a| a.client_id == account.client_id)
        {
            if previous.subject != account.subject {
                return Err("Регистрация связана с другой учётной записью".into());
            }
            *previous = account;
        } else {
            vault.data.accounts.push(account);
        }
        if let Err(error) = vault.save() {
            std::mem::swap(&mut vault.data.accounts, &mut old);
            return Err(error);
        }
        Ok(info)
    }
    fn access_token(&self, id: &str) -> Result<String, String> {
        let mut vault = self.0.lock().map_err(|_| "Хранилище подписки недоступно")?;
        let account = vault
            .data
            .accounts
            .iter_mut()
            .find(|a| a.client_id == id)
            .ok_or("Выберите исходный аккаунт ChatGPT")?;
        let saved = account
            .credentials
            .as_ref()
            .filter(|c| permits(&c.scope))
            .ok_or("Разрешите использование подписки в выбранном аккаунте")?;
        if saved.expires_at > now() + 60 && !saved.access_token.is_empty() {
            return Ok(saved.access_token.clone());
        }
        let refresh = saved
            .refresh_token
            .as_deref()
            .ok_or("Сессия истекла. Войдите снова.")?;
        let http = http()?;
        let response = request_json(
            http.post(TOKEN)
                .form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", id),
                    ("refresh_token", refresh),
                    ("resource", RESOURCE),
                ])
                .send()
                .map_err(|_| "Не удалось обновить сессию ChatGPT")?,
        )?;
        let id_token = if let Some(token) = response["id_token"].as_str() {
            let claims = verify_identity(&http, token, id, None)?;
            if claims["sub"].as_str() != Some(account.subject.as_str()) {
                return Err("Обновление вернуло другой аккаунт".into());
            }
            token.to_owned()
        } else {
            saved.id_token.clone()
        };
        let next = credentials(&response, id_token)?;
        let token = next.access_token.clone();
        let permitted = permits(&next.scope);
        account.credentials = Some(next);
        // Never continue inference if the rotated credentials could not be persisted.
        vault.save()?;
        if !permitted || token.is_empty() {
            return Err("Разрешение подписки отсутствует. Войдите снова.".into());
        }
        Ok(token)
    }
    pub fn models(&self, id: &str) -> Result<Vec<PlanModel>, String> {
        let token = self.access_token(id)?;
        let response = request_json(
            http()?
                .get(format!("{RESOURCE}/models"))
                .bearer_auth(token)
                .send()
                .map_err(|_| "Не удалось получить каталог ChatGPT")?,
        )?;
        parse_models(&response)
    }
    pub fn sign_out(&self, id: &str) -> Result<bool, String> {
        let mut vault = self.0.lock().map_err(|_| "Хранилище подписки недоступно")?;
        let account = vault
            .data
            .accounts
            .iter_mut()
            .find(|a| a.client_id == id)
            .ok_or("Аккаунт не найден")?;
        let mut revoked = account.credentials.is_none();
        if let Some(creds) = &account.credentials {
            if let Some(refresh) = &creds.refresh_token {
                let attempt = || -> Result<bool, String> {
                    let http = http()?;
                    let metadata = request_json(
                        http.get(format!("{ISSUER}/.well-known/openid-configuration"))
                            .send()
                            .map_err(|_| "Нет OpenID metadata")?,
                    )?;
                    let endpoint = Url::parse(
                        metadata["revocation_endpoint"]
                            .as_str()
                            .ok_or("Нет revocation endpoint")?,
                    )
                    .map_err(|_| "Некорректный revocation endpoint")?;
                    if metadata["issuer"] != ISSUER
                        || endpoint.origin().ascii_serialization() != ISSUER
                        || !endpoint.username().is_empty()
                        || endpoint.password().is_some()
                    {
                        return Err("Недопустимый revocation endpoint".into());
                    }
                    Ok(http
                        .post(endpoint)
                        .form(&[
                            ("token", refresh.as_str()),
                            ("token_type_hint", "refresh_token"),
                            ("client_id", id),
                        ])
                        .send()
                        .map_err(|_| "Ошибка отзыва сессии")?
                        .status()
                        .is_success())
                };
                revoked = attempt().unwrap_or(false);
            }
        }
        account.credentials = None;
        vault.save()?;
        Ok(revoked)
    }
    pub fn start(&self, account: String, model: String, input: Vec<(String, String)>) -> Run {
        let this = self.clone();
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        thread::spawn(move || {
            let result = (|| {
                let request = request_body(&model, &input)?;
                let token = this.access_token(&account)?;
                if flag.load(Ordering::Relaxed) {
                    return Ok(false);
                }
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|_| "Не удалось запустить поток ChatGPT")?;
                runtime.block_on(stream_response(token, request, &flag, &tx))
            })();
            match result {
                Ok(ok) => {
                    let _ = tx.send(Event::Finished(ok));
                }
                Err(error) => {
                    let _ = tx.send(Event::Error(error));
                    let _ = tx.send(Event::Finished(false));
                }
            }
        });
        Run { rx, cancel }
    }
}
fn parse_models(response: &Value) -> Result<Vec<PlanModel>, String> {
    let mut models = Vec::<PlanModel>::new();
    for item in response["models"]
        .as_array()
        .ok_or("Не получен каталог моделей ChatGPT")?
    {
        if item["visibility"] != "list" {
            continue;
        }
        if let (Some(slug), Some(name)) = (item["slug"].as_str(), item["display_name"].as_str()) {
            if !slug.is_empty() && !name.is_empty() && !models.iter().any(|m| m.slug == slug) {
                models.push(PlanModel {
                    slug: slug.into(),
                    name: name.into(),
                });
            }
        }
    }
    if models.is_empty() {
        return Err("Нет доступных для выбора моделей подписки".into());
    }
    Ok(models)
}
fn request_body(model: &str, input: &[(String, String)]) -> Result<Value, String> {
    if model.is_empty()
        || input.is_empty()
        || input.last().is_none_or(|(role, _)| role != "user")
        || input
            .iter()
            .any(|(role, _)| role != "user" && role != "assistant")
    {
        return Err("Некорректный запрос ChatGPT".into());
    }
    let request = json!({"model":model,"input":input.iter().map(|(role, content)| json!({"role":role,"content":content})).collect::<Vec<_>>(),"store":false,"stream":true});
    if request.to_string().len() > 1024 * 1024 {
        return Err(
            "Локальный диалог слишком большой для первой версии провайдера. Создайте новый чат."
                .into(),
        );
    }
    Ok(request)
}
#[derive(Default)]
struct Sse {
    pending: Vec<u8>,
    data: Vec<u8>,
}
impl Sse {
    fn feed(&mut self, chunk: &[u8]) -> Result<Vec<Value>, String> {
        self.pending.extend_from_slice(chunk);
        if self.pending.len() + self.data.len() > MAX_JSON as usize {
            return Err("Слишком большое событие ChatGPT".into());
        }
        let mut events = Vec::new();
        while let Some(pos) = self.pending.iter().position(|&b| b == b'\n') {
            let bytes = self.pending.drain(..=pos).collect::<Vec<_>>();
            let line = bytes.strip_suffix(b"\n").unwrap_or(&bytes);
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            if line.is_empty() {
                if !self.data.is_empty() {
                    if self.data != b"[DONE]" {
                        events.push(
                            serde_json::from_slice(&self.data)
                                .map_err(|_| "Некорректное событие ChatGPT")?,
                        );
                    }
                    self.data.clear();
                }
            } else if let Some(data) = line.strip_prefix(b"data:") {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data
                    .extend_from_slice(data.strip_prefix(b" ").unwrap_or(data));
            }
        }
        Ok(events)
    }
}
async fn cancelled(flag: &AtomicBool) {
    while !flag.load(Ordering::Relaxed) {
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}
async fn stream_response(
    token: String,
    body: Value,
    flag: &AtomicBool,
    tx: &mpsc::Sender<Event>,
) -> Result<bool, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| "Не удалось настроить HTTPS")?;
    let request = client
        .post(format!("{RESOURCE}/responses"))
        .bearer_auth(token)
        .json(&body)
        .send();
    let mut response = tokio::select! {
        _ = cancelled(flag) => return Ok(false),
        r = request => r.map_err(|_| "Не удалось отправить запрос ChatGPT")?,
    };
    if !response.status().is_success() {
        return Err(status_message(response.status().as_u16()));
    }
    if !response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|s| s.starts_with("text/event-stream"))
    {
        return Err("OpenAI не вернул ожидаемый поток событий".into());
    }
    let mut parser = Sse::default();
    let mut answer = String::new();
    loop {
        let chunk = tokio::select! {
            _ = cancelled(flag) => return Ok(false),
            r = response.chunk() => r.map_err(|_| "Поток ChatGPT прерван")?,
        };
        let Some(chunk) = chunk else {
            return Err("Поток завершился без подтверждения ответа".into());
        };
        for event in parser.feed(&chunk)? {
            match event["type"].as_str().unwrap_or("") {
                "response.output_text.delta" | "response.refusal.delta" => {
                    if let Some(delta) = event["delta"].as_str() {
                        if answer.len() + delta.len() > 1024 * 1024 {
                            return Err("Ответ превысил локальный предел размера".into());
                        }
                        answer.push_str(delta);
                        let _ = tx.send(Event::Delta(delta.to_owned()));
                    }
                }
                "response.completed" => {
                    if answer.is_empty() {
                        return Err("ChatGPT завершил запрос без текстового ответа".into());
                    }
                    let _ = tx.send(Event::Answer(answer));
                    return Ok(true);
                }
                "response.failed" | "response.incomplete" | "error" => {
                    let code = event["response"]["error"]["code"]
                        .as_str()
                        .or_else(|| event["code"].as_str())
                        .unwrap_or("");
                    return Err(match code {
                        "subscription_sharing_usage_limit_exceeded"
                        | "subscription_sharing_usage_unavailable" => status_message(429),
                        "subscription_sharing_unsupported_capability" => {
                            "Модель или возможность недоступна в режиме подписки.".into()
                        }
                        _ => "ChatGPT не завершил запрос. Неполный ответ не сохранён.".into(),
                    });
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn callback_requires_state_and_registration() {
        assert!(callback(
            "GET /auth/callback?state=wrong&code=x&client_id=oaiapp_123 HTTP/1.1",
            "right",
            None
        )
        .unwrap()
        .is_none());
        assert!(callback(
            "GET /auth/callback?state=right&state=right&code=x&client_id=oaiapp_123 HTTP/1.1",
            "right",
            None
        )
        .unwrap()
        .is_none());
        assert!(callback(
            "GET /auth/callback?state=right&code=x HTTP/1.1",
            "right",
            None
        )
        .is_err());
        assert!(callback(
            "GET /auth/callback?state=right&code=x&client_id=oaiapp_other HTTP/1.1",
            "right",
            Some("oaiapp_123")
        )
        .is_err());
        assert!(callback(
            "GET /auth/callback?state=right&error=access_denied HTTP/1.1",
            "right",
            None
        )
        .is_err());
        assert_eq!(
            callback(
                "GET /auth/callback?state=right&code=x&client_id=oaiapp_123 HTTP/1.1",
                "right",
                None
            )
            .unwrap()
            .unwrap()
            .client_id,
            "oaiapp_123"
        );
    }
    #[test]
    fn catalog_scopes_and_stream_contract() {
        assert!(!permits("chatgpt.tokens.use.direct"));
        assert!(permits(SCOPES));
        let models = parse_models(&json!({"models":[{"slug":"a","display_name":"A","visibility":"list"},{"slug":"b","display_name":"B","visibility":"hidden"}]})).unwrap();
        assert_eq!(
            models,
            vec![PlanModel {
                slug: "a".into(),
                name: "A".into()
            }]
        );
        let body = request_body("a", &[("user".into(), "hello".into())]).unwrap();
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert!(body.get("previous_response_id").is_none());
        let mut parser = Sse::default();
        assert!(parser
            .feed(b"data: {\"type\":\"response.output_")
            .unwrap()
            .is_empty());
        let events = parser.feed(b"text.delta\",\"delta\":\"hello\"}\r\n\r\ndata: {\"type\":\"response.completed\"}\n\n").unwrap();
        assert_eq!(events[0]["delta"], "hello");
        assert_eq!(events[1]["type"], "response.completed");
    }
    #[cfg(windows)]
    #[test]
    fn vault_encrypted_and_exclusive() {
        let temp = tempfile::tempdir().unwrap();
        let vault = Subscription::open(temp.path()).unwrap();
        let host = vault.0.lock().unwrap().data.host_id.clone();
        assert!(!fs::read(temp.path().join("accounts.dpapi"))
            .unwrap()
            .windows(host.len())
            .any(|w| w == host.as_bytes()));
        assert!(Subscription::open(temp.path()).is_err());
        let signin = vault.begin_sign_in(None).unwrap();
        let url = Url::parse(&signin.authorization_url).unwrap();
        let query = url.query_pairs().into_owned().collect::<HashMap<_, _>>();
        assert_eq!(query["client_id"], "dynamic_agent_client");
        assert_eq!(query["agent_name_hint"], "Rust CoS");
        assert_eq!(query["ext_agent_host_id"], host);
        assert_eq!(
            query["code_challenge"],
            URL_SAFE_NO_PAD.encode(Sha256::digest(signin.verifier.as_bytes()))
        );
        drop(signin);
        drop(vault);
        assert_eq!(
            Subscription::open(temp.path())
                .unwrap()
                .0
                .lock()
                .unwrap()
                .data
                .host_id,
            host
        );
    }
}
