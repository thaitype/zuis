---
title: OIDC
status: active
follows: [PRN-11]
---

OIDC is on when `ZUIS_AUTH_OIDC_ISSUER` is set (`SERVER-9`). zuisd reads the issuer's discovery
document (`<issuer>/.well-known/openid-configuration`, whose `issuer` must be the configured one to
the letter) and its JWKS. Every address in the discovery document must be `https`, or `http` on a
loopback address. Only RS256 keys (RSA of 2048 bits or more) and ES256 keys (P-256) are used; a key
for encryption or for another algorithm is left out. A token with an unknown `kid` makes zuisd fetch
the JWKS again, at most once a minute. The keys of a fetch replace the old ones. A check that fails
for any reason refuses the request; there is no fallback to older keys. Each request to the IdP is
given 5 seconds, is never redirected, and its answer is at most 1 MiB. `GET /v1/auth/status` gives
`oidc` with the IdP's `token_endpoint` as `token_url` and zuis's audience, and `ways` has `oidc`;
`oidc` is `null` while the discovery document is not known, from a fetch or from the JWKS file.

**Login.** zuisd does the login itself, and the browser never holds a token.

- `GET /v1/auth/oidc/start?return=<path>` begins an authorization code login with PKCE `S256`,
  `state`, `nonce`, the scope `openid` and the `audience` parameter, and answers 302 to the IdP's
  authorization endpoint. The `redirect_uri` is `ZUIS_PUBLIC_URL` with
  `/v1/auth/oidc/callback`. The login is kept in memory for 10 minutes, at most 64 at a time (the
  oldest is dropped), and bound to the browser by a `__Host-zuis_oidc` cookie that holds a hash of
  `state` (`HttpOnly`, `Secure`, `SameSite=Lax`, `Path=/`, `Max-Age=600`; `zuis_oidc` without
  `Secure` with the insecure opt-in). The return path is kept with the login: it is used only if it
  is a path of this site, which starts with one `/` and holds only visible ASCII characters and no
  `\`; anything else, a missing one included, is `/`.
- `GET /v1/auth/oidc/callback` checks that `state` matches the login and the cookie and is used
  once, exchanges the code with the verifier and the client secret, and checks the ID token: the
  signature, `iss` exactly, `aud` holding the client id, `azp` if present, `nonce`, and `exp` and
  `iat` with 60 seconds of leeway. The client authenticates with its secret in HTTP Basic auth
  (`client_secret_basic`). The access token of the same exchange must be a JWT that passes the
  checks of an IdP bearer token (below), with `aud` holding `ZUIS_AUTH_OIDC_AUDIENCE`, and
  its `sub` must be the ID token's. Then zuisd makes a session with `via` `web-oidc` and the
  `sub` as actor, clears the login cookie and redirects (302) to the return path. A callback that
  fails (an unknown or used `state`, a cookie that is not this login's, an `error` from the IdP,
  a refused code, a token that does not check) is 502 `oidc_failed` as an ordinary error
  body, with none of the IdP's text in it; an IdP that does not answer is 503 `idp_unavailable`.
  The login is used up by the first callback, whatever its outcome.
- zuisd keeps no list of people. Any account for which the IdP issues a token with zuis's
  audience gets in. zuisd keeps no IdP token after the login.

**The IdP's tokens.** A bearer JWT from the issuer is accepted when its signature checks against
the JWKS, `iss` is exact, `aud` holds `ZUIS_AUTH_OIDC_AUDIENCE`, `exp` has not passed, `nbf` if
present is not more than 60 seconds ahead, `sub` is a text of 1 to 256 bytes, there is no `nonce`
claim (that is an ID token's), and `typ`, if the IdP sets it, is `at+jwt`,
`application/at+jwt` or `JWT`, in any case; any other `typ` is refused. `JWT` is let in because
some providers put it on their JWT access tokens, and it costs nothing: what keeps an ID token
from passing as an access token is the audience, since an ID token's `aud` is the client
(`ZUIS_AUTH_OIDC_CLIENT_ID`), and zuisd does not start when that is also
`ZUIS_AUTH_OIDC_AUDIENCE` (`SERVER-9`). An opaque token is refused. Its `via` is `client-oidc` and
its actor the `sub`. Disabling a client at the IdP takes
effect when its tokens end.

**The JWKS file.** After each fetch, zuisd writes the issuer, the discovery document, the JWKS and
the time to the JWKS file (`SERVER-3`), by a temporary file and a rename. At start it reads the
file only if its issuer is `ZUIS_AUTH_OIDC_ISSUER`, and replaces a file for another issuer. The
file holds public keys only and makes no token pass a check it would fail. A file that is a link,
is bigger than 1 MiB or does not parse is ignored.

**The IdP down.** zuisd tries the IdP once at start. When it does not answer, or sends a document
that does not do, zuisd starts all the same, warns, and keeps trying in the background: after 30
seconds, then twice as long each time up to 5 minutes. While it answers, zuisd fetches again every 5
minutes. Meanwhile the local ways work, IdP tokens are checked with the keys from the JWKS file, and
an OIDC login gets 503 `idp_unavailable`; so does a callback whose code exchange cannot reach the
IdP. `oidc` in the status keeps the token URL of the file.
