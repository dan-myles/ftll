// OpenSSL's control macros and advancing DER pointers cannot cross Blood's slice ABI directly.
#include <openssl/ssl.h>
#include <openssl/err.h>
#include <openssl/x509v3.h>
#include <limits.h>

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

int ftll_ssl_generate(unsigned char *cert, size_t clen, unsigned char *key, size_t klen,
                      unsigned int *cn, unsigned int *kn) {
    EVP_PKEY *p = EVP_EC_gen("prime256v1");
    X509 *x = X509_new();
    X509_NAME *name = X509_NAME_new();
    PKCS8_PRIV_KEY_INFO *info = p ? EVP_PKEY2PKCS8(p) : NULL;
    X509_EXTENSION *san = X509V3_EXT_conf_nid(NULL, NULL, NID_subject_alt_name, "DNS:ftll-commander");
    int ok = 0;
    if (!p || !name || !x || !info || !san || !X509_set_version(x, 2) ||
        !ASN1_INTEGER_set(X509_get_serialNumber(x), 1) ||
        !X509_gmtime_adj(X509_getm_notBefore(x), -86400) ||
        !X509_gmtime_adj(X509_getm_notAfter(x), 315360000L) ||
        !X509_set_pubkey(x, p) ||
        !X509_NAME_add_entry_by_txt(name, "CN", MBSTRING_ASC,
                                    (const unsigned char *)"ftll-commander", -1, -1, 0) ||
        !X509_set_subject_name(x, name) || !X509_set_issuer_name(x, name) ||
        !X509_add_ext(x, san, -1) || X509_sign(x, p, EVP_sha256()) <= 0) goto done;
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

SSL *ftll_ssl_new(int fd, int server, const unsigned char *cert, size_t clen,
                  const unsigned char *key, size_t klen) {
    SSL_CTX *ctx = SSL_CTX_new(server ? TLS_server_method() : TLS_client_method());
    SSL *ssl = NULL;
    if (!ctx || !SSL_CTX_set_min_proto_version(ctx, TLS1_3_VERSION) ||
        !SSL_CTX_set_max_proto_version(ctx, TLS1_3_VERSION) ||
        (server && !identity(ctx, cert, clen, key, klen))) goto done;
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
