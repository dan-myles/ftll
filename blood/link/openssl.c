// OpenSSL's control macros and advancing DER pointers cannot cross Blood's slice ABI directly.
#include <openssl/ssl.h>
#include <openssl/err.h>
#include <openssl/x509v3.h>
#ifdef __APPLE__
#include <Security/Security.h>
#endif
#include <arpa/inet.h>
#include <limits.h>
#include <string.h>

static int identity(SSL_CTX *ctx, const unsigned char *cert, size_t clen,
                    const unsigned char *key, size_t klen) {
    if (!clen || !klen || clen > LONG_MAX || klen > LONG_MAX) return 0;
    const unsigned char *c = cert, *k = key;
    X509 *x = d2i_X509(NULL, &c, (long)clen);
    PKCS8_PRIV_KEY_INFO *info = d2i_PKCS8_PRIV_KEY_INFO(NULL, &k, (long)klen);
    EVP_PKEY *p = info ? EVP_PKCS82PKEY(info) : NULL;
    int ok = x && p && c == cert + clen && k == key + klen &&
             SSL_CTX_use_certificate(ctx, x) == 1 &&
             SSL_CTX_use_PrivateKey(ctx, p) == 1 && SSL_CTX_check_private_key(ctx) == 1;
    EVP_PKEY_free(p);
    PKCS8_PRIV_KEY_INFO_free(info);
    X509_free(x);
    return ok;
}

int ftll_ssl_check(const unsigned char *cert, size_t clen, const unsigned char *key, size_t klen) {
    SSL_CTX *ctx = SSL_CTX_new(TLS_server_method());
    int ok = ctx && identity(ctx, cert, clen, key, klen);
    SSL_CTX_free(ctx);
    return ok;
}

int ftll_ssl_generate(const unsigned char *seed, size_t len, unsigned char *cert, size_t clen, unsigned char *key, size_t klen,
                      unsigned int *cn, unsigned int *kn) {
    if (len != 0 && len != 32) return 0;
    EVP_PKEY *p = len ? EVP_PKEY_new_raw_private_key(EVP_PKEY_ED25519, NULL, seed, len)
                      : EVP_EC_gen("prime256v1");
    X509 *x = X509_new();
    X509_NAME *name = X509_NAME_new();
    PKCS8_PRIV_KEY_INFO *info = p ? EVP_PKEY2PKCS8(p) : NULL;
    X509_EXTENSION *san = X509V3_EXT_conf_nid(NULL, NULL, NID_subject_alt_name,
        len ? "DNS:ftll-relay" : "DNS:ftll-commander");
    int ok = 0;
    if (!p || !name || !x || !info || !san || !X509_set_version(x, 2) ||
        !ASN1_INTEGER_set(X509_get_serialNumber(x), 1) ||
        !X509_gmtime_adj(X509_getm_notBefore(x), -86400) ||
        !X509_gmtime_adj(X509_getm_notAfter(x), 315360000L) ||
        !X509_set_pubkey(x, p) ||
        !X509_NAME_add_entry_by_txt(name, "CN", MBSTRING_ASC,
                                    (const unsigned char *)(len ? "ftll-relay" : "ftll-commander"), -1, -1, 0) ||
        !X509_set_subject_name(x, name) || !X509_set_issuer_name(x, name) ||
        !X509_add_ext(x, san, -1) || X509_sign(x, p, len ? NULL : EVP_sha256()) <= 0) goto done;
    int a = i2d_X509(x, NULL), b = i2d_PKCS8_PRIV_KEY_INFO(info, NULL);
    if (a <= 0 || b <= 0 || (size_t)a > clen || (size_t)b > klen) goto done;
    if (i2d_X509(x, &cert) != a || i2d_PKCS8_PRIV_KEY_INFO(info, &key) != b) goto done;
    *cn = a;
    *kn = b;
    ok = 1;
done:
    X509_NAME_free(name);
    X509_EXTENSION_free(san);
    PKCS8_PRIV_KEY_INFO_free(info);
    X509_free(x);
    EVP_PKEY_free(p);
    return ok;
}

static int select_http(SSL *ssl, const unsigned char **out, unsigned char *len,
                       const unsigned char *in, unsigned int n, void *arg) {
    (void)ssl;
    (void)arg;
    static const unsigned char http[] = {8,'h','t','t','p','/','1','.','1'};
    return SSL_select_next_proto((unsigned char **)out, len, http, sizeof(http), in, n)
        == OPENSSL_NPN_NEGOTIATED ? SSL_TLSEXT_ERR_OK : SSL_TLSEXT_ERR_ALERT_FATAL;
}

SSL *ftll_ssl_new(int fd, int server, const unsigned char *cert, size_t clen,
                  const unsigned char *key, size_t klen) {
    SSL_CTX *ctx = SSL_CTX_new(server ? TLS_server_method() : TLS_client_method());
    SSL *ssl = NULL;
    if (!ctx || !SSL_CTX_set_min_proto_version(ctx, TLS1_3_VERSION) ||
        !SSL_CTX_set_max_proto_version(ctx, TLS1_3_VERSION) ||
        (server && !identity(ctx, cert, clen, key, klen))) goto done;
    if (server == 2) SSL_CTX_set_alpn_select_cb(ctx, select_http, NULL);
    ssl = SSL_new(ctx);
    if (!ssl || SSL_set_fd(ssl, fd) != 1 ||
        (!server && !SSL_set_tlsext_host_name(ssl, "ftll-commander"))) {
        SSL_free(ssl);
        ssl = NULL;
    } else if (server) SSL_set_accept_state(ssl);
    else SSL_set_connect_state(ssl);
done:
    SSL_CTX_free(ctx);
    return ssl;
}

void ftll_ssl_free(SSL *s) { SSL_free(s); }
int ftll_ssl_pending(SSL *s) { return SSL_pending(s); }

int ftll_ssl_peer(SSL *s, unsigned char *out, size_t cap) {
    X509 *x = SSL_get0_peer_certificate(s);
    unsigned int len = 0;
    return cap == 32 && x && X509_digest(x, EVP_sha256(), out, &len) && len == 32;
}

static int result(SSL *s, int rc) {
    if (rc > 0) return rc;
    switch (SSL_get_error(s, rc)) {
        case SSL_ERROR_WANT_READ: return -2;
        case SSL_ERROR_WANT_WRITE: return -3;
        case SSL_ERROR_ZERO_RETURN: return 0;
        default: return -1;
    }
}

int ftll_ssl_step(SSL *s) {
    ERR_clear_error();
    return result(s, SSL_do_handshake(s));
}

int ftll_ssl_read(SSL *s, unsigned char *p, size_t len) {
    ERR_clear_error();
    return result(s, SSL_read(s, p, len > INT_MAX ? INT_MAX : (int)len));
}

int ftll_ssl_write(SSL *s, const unsigned char *p, size_t len) {
    ERR_clear_error();
    return result(s, SSL_write(s, p, len > INT_MAX ? INT_MAX : (int)len));
}

// Avoid OpenSSL's build-time CA path and environment overrides.
static int system_roots(SSL_CTX *ctx) {
#ifdef __APPLE__
    CFArrayRef anchors = NULL;
    if (SecTrustCopyAnchorCertificates(&anchors) != errSecSuccess || !anchors) return 0;
    X509_STORE *store = SSL_CTX_get_cert_store(ctx);
    int loaded = 0;
    for (CFIndex i = 0; i < CFArrayGetCount(anchors); ++i) {
        SecCertificateRef anchor = (SecCertificateRef)CFArrayGetValueAtIndex(anchors, i);
        CFDataRef der = SecCertificateCopyData(anchor);
        if (!der) continue;
        const unsigned char *p = CFDataGetBytePtr(der);
        X509 *cert = d2i_X509(NULL, &p, CFDataGetLength(der));
        if (cert && X509_STORE_add_cert(store, cert)) loaded = 1;
        X509_free(cert);
        CFRelease(der);
    }
    CFRelease(anchors);
    return loaded;
#else
    static const char *const bundles[] = {
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/ssl/ca-bundle.pem",
        "/etc/ssl/cert.pem"
    };
    for (size_t i = 0; i < sizeof(bundles) / sizeof(*bundles); ++i) {
        if (SSL_CTX_load_verify_file(ctx, bundles[i])) {
            STACK_OF(X509) *roots = X509_STORE_get1_all_certs(SSL_CTX_get_cert_store(ctx));
            int loaded = sk_X509_num(roots) > 0;
            sk_X509_pop_free(roots, X509_free);
            if (loaded) return 1;
        }
        ERR_clear_error();
    }
    return 0;
#endif
}

SSL *ftll_ssl_relay(int fd, const unsigned char *name, size_t len, int pinned, int *no_roots) {
    *no_roots = 0;
    if (!len || len > 253 || memchr(name, 0, len)) return NULL;
    char host[254];
    memcpy(host, name, len);
    host[len] = 0;
    SSL_CTX *ctx = SSL_CTX_new(TLS_client_method());
    if (!ctx) return NULL;
    SSL *s = NULL;
    if (!SSL_CTX_set_min_proto_version(ctx, TLS1_3_VERSION)) goto done;
    if (!pinned) {
        if (!system_roots(ctx)) {
            *no_roots = 1;
            goto done;
        }
        SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL);
    }
    s = SSL_new(ctx);
    if (s && (!SSL_set_fd(s, fd) || !SSL_set_tlsext_host_name(s, host) ||
              (!pinned && !SSL_set1_dnsname(s, host)))) {
        SSL_free(s);
        s = NULL;
    }
    if (s) SSL_set_connect_state(s);
done:
    SSL_CTX_free(ctx);
    return s;
}

int ftll_ssl_relay_pin(SSL *s, const unsigned char *expected, size_t len) {
    X509 *x = SSL_get0_peer_certificate(s);
    EVP_PKEY *peer = x ? X509_get0_pubkey(x) : NULL;
    unsigned char actual[32];
    size_t n = sizeof(actual);
    return len == n && peer && EVP_PKEY_is_a(peer, "ED25519") &&
           EVP_PKEY_get_raw_public_key(peer, actual, &n) && n == len &&
           CRYPTO_memcmp(actual, expected, len) == 0;
}

int ftll_ssl_relay_auth(SSL *s, const unsigned char *seed, size_t len,
                        unsigned char *out, size_t cap) {
    if (len != 32 || cap != 113) return 0;
    static const char label[] = "iroh-relay handshake v1";
    unsigned char material[32];
    EVP_PKEY *p = EVP_PKEY_new_raw_private_key(EVP_PKEY_ED25519, NULL, seed, len);
    EVP_MD_CTX *ctx = EVP_MD_CTX_new();
    size_t n = 32, sig = 64;
    int ok = p && ctx && EVP_PKEY_get_raw_public_key(p, out, &n) && n == 32 &&
        SSL_export_keying_material(s, material, sizeof(material), label, sizeof(label)-1, out, n, 1) &&
        EVP_DigestSignInit(ctx, NULL, NULL, NULL, p) == 1 &&
        EVP_DigestSign(ctx, out + 33, &sig, material, 16) == 1 && sig == 64;
    if (ok) {
        out[32] = 64;
        memcpy(out+97, material+16, 16);
    }
    OPENSSL_cleanse(material, sizeof(material));
    EVP_MD_CTX_free(ctx);
    EVP_PKEY_free(p);
    return ok;
}

// EVP owns the opaque signing context and raw Ed25519 key for each operation.
int ftll_ssl_sign(const unsigned char *seed, size_t n, const unsigned char *message,
                  size_t len, unsigned char *signature, size_t cap) {
    if (n != 32 || cap != 64) return 0;
    EVP_PKEY *key = EVP_PKEY_new_raw_private_key(EVP_PKEY_ED25519, NULL, seed, n);
    EVP_MD_CTX *ctx = EVP_MD_CTX_new();
    int ok = key && ctx && EVP_DigestSignInit(ctx, NULL, NULL, NULL, key) == 1 &&
             EVP_DigestSign(ctx, signature, &cap, message, len) == 1 && cap == 64;
    EVP_MD_CTX_free(ctx);
    EVP_PKEY_free(key);
    return ok;
}

int ftll_ssl_verify(const unsigned char *id, size_t n, const unsigned char *message,
                    size_t len, const unsigned char *signature, size_t cap) {
    if (n != 32 || cap != 64) return 0;
    EVP_PKEY *key = EVP_PKEY_new_raw_public_key(EVP_PKEY_ED25519, NULL, id, n);
    EVP_MD_CTX *ctx = EVP_MD_CTX_new();
    int ok = key && ctx && EVP_DigestVerifyInit(ctx, NULL, NULL, NULL, key) == 1 &&
             EVP_DigestVerify(ctx, signature, cap, message, len) == 1;
    EVP_MD_CTX_free(ctx);
    EVP_PKEY_free(key);
    return ok;
}

// See qad.patch for the address discovery transport parameter and frame handling.
int ftll_ssl_qad_enable(SSL *s);

SSL *ftll_ssl_qad(int fd, const unsigned char *name, size_t len,
                  const unsigned char *ip, size_t n, unsigned short port,
                  int pinned, int *no_roots) {
    static const unsigned char alpn[] = "\013/iroh-qad/0";
    *no_roots = 0;
    if (n != 4 || !port || !len || len > 253 || memchr(name, 0, len)) return NULL;
    char host[254];
    memcpy(host, name, len);
    host[len] = 0;
    SSL_CTX *ctx = SSL_CTX_new(OSSL_QUIC_client_method());
    SSL *s = NULL;
    BIO_ADDR *addr = BIO_ADDR_new();
    if (!ctx || !addr || SSL_CTX_set_alpn_protos(ctx, alpn, sizeof(alpn)-1) != 0) goto done;
    if (!pinned) {
        if (!system_roots(ctx)) {
            *no_roots = 1;
            goto done;
        }
        SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER, NULL);
    }
    s = SSL_new(ctx);
    if (!s) goto done;
    BIO *bio = BIO_new_dgram(fd, BIO_NOCLOSE);
    if (!bio) goto failed;
    SSL_set_bio(s, bio, bio);
    if (!SSL_set_blocking_mode(s, 0) || !SSL_set_tlsext_host_name(s, host) ||
        (!pinned && !SSL_set1_dnsname(s, host)) ||
        !BIO_ADDR_rawmake(addr, AF_INET, ip, n, htons(port)) ||
        !SSL_set1_initial_peer_addr(s, addr) || !ftll_ssl_qad_enable(s)) goto failed;
    SSL_set_connect_state(s);
    goto done;
failed:
    SSL_free(s);
    s = NULL;
done:
    BIO_ADDR_free(addr);
    SSL_CTX_free(ctx);
    return s;
}

// Bind an incoming relay proof to this TLS session. Keep the OpenSSL
// exporter call beside the client code so the label and context agree.
int ftll_ssl_relay_proof(SSL *s, const unsigned char *proof, size_t n) {
    if (n != 113 || proof[32] != 64 || !SSL_is_init_finished(s)) return 0;
    static const char label[] = "iroh-relay handshake v1";
    unsigned char material[32];
    int ok = SSL_export_keying_material(s, material, sizeof(material), label,
                                       sizeof(label)-1, proof, 32, 1) &&
             CRYPTO_memcmp(material+16, proof+97, 16) == 0 &&
             ftll_ssl_verify(proof, 32, material, 16, proof+33, 64);
    OPENSSL_cleanse(material, sizeof(material));
    return ok;
}

// Address discovery has its own ALPN and certificate context. The marker
// opts only this listener into qad.patch's send-side transport parameter.
static int select_qad(SSL *s, const unsigned char **out, unsigned char *len,
                      const unsigned char *in, unsigned int n, void *arg) {
    (void)s;
    (void)arg;
    static const unsigned char protocol[] = "\013/iroh-qad/0";
    return SSL_select_next_proto((unsigned char **)out, len, protocol,
                                 sizeof(protocol)-1, in, n) == OPENSSL_NPN_NEGOTIATED
        ? SSL_TLSEXT_ERR_OK : SSL_TLSEXT_ERR_ALERT_FATAL;
}

SSL *ftll_ssl_qad_listener(int fd, const unsigned char *cert, size_t n,
                           const unsigned char *key, size_t len) {
    SSL_CTX *ctx = SSL_CTX_new(OSSL_QUIC_server_method());
    SSL *s = NULL;
    if (!ctx || !identity(ctx, cert, n, key, len) || !SSL_CTX_set_app_data(ctx, ctx))
        goto done;
    SSL_CTX_set_alpn_select_cb(ctx, select_qad, NULL);
    s = SSL_new_listener(ctx, 0);
    if (!s) goto done;
    BIO *bio = BIO_new_dgram(fd, BIO_NOCLOSE);
    if (!bio) goto failed;
    SSL_set_bio(s, bio, bio);
    if (SSL_set_blocking_mode(s, 0) && SSL_listen(s)) goto done;
failed:
    SSL_free(s);
    s = NULL;
done:
    SSL_CTX_free(ctx);
    return s;
}
