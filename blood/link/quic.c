// OpenSSL requires C callbacks to negotiate ALPN and RFC 7250 raw keys on QUIC connections.
#include <openssl/ssl.h>
#include <openssl/quic.h>
#include <openssl/err.h>
#include <openssl/x509_vfy.h>
#include <arpa/inet.h>
#include <string.h>

static const unsigned char alpn[] = {6,'f','t','l','l','/','1'};

static int select_ftll(SSL *s, const unsigned char **out, unsigned char *len,
                       const unsigned char *in, unsigned int n, void *arg) {
    (void)s;
    (void)arg;
    return SSL_select_next_proto((unsigned char **)out, len, alpn, sizeof(alpn), in, n)
        == OPENSSL_NPN_NEGOTIATED ? SSL_TLSEXT_ERR_OK : SSL_TLSEXT_ERR_ALERT_FATAL;
}

static int raw_ed25519(X509_STORE_CTX *store, void *unused) {
    (void)unused;
    EVP_PKEY *peer = X509_STORE_CTX_get0_rpk(store);
    return peer && EVP_PKEY_is_a(peer, "ED25519");
}

int ftll_ssl_public(const unsigned char *seed, size_t n, unsigned char *out, size_t len) {
    if (n != 32 || len != 32) return 0;
    EVP_PKEY *key = EVP_PKEY_new_raw_private_key(EVP_PKEY_ED25519, NULL, seed, n);
    int ok = key && EVP_PKEY_get_raw_public_key(key, out, &len) && len == 32;
    EVP_PKEY_free(key);
    return ok;
}

SSL *ftll_ssl_quic(int fd, const unsigned char *seed, size_t n,
                   const unsigned char *ip, size_t len, unsigned short port) {
    if (n != 32 || (len != 0 && len != 4 && len != 16)) return NULL;
    int server = len == 0;
    SSL_CTX *ctx = SSL_CTX_new(server ? OSSL_QUIC_server_method() : OSSL_QUIC_client_method());
    EVP_PKEY *key = EVP_PKEY_new_raw_private_key(EVP_PKEY_ED25519, NULL, seed, n);
    BIO_ADDR *addr = BIO_ADDR_new();
    SSL *s = NULL;
    unsigned char rpk = TLSEXT_cert_type_rpk;
    if (!ctx || !key || !addr ||
        !SSL_CTX_set1_client_cert_type(ctx, &rpk, 1) ||
        !SSL_CTX_set1_server_cert_type(ctx, &rpk, 1) ||
        !SSL_CTX_use_PrivateKey(ctx, key)) goto done;
    SSL_CTX_set_verify(ctx, SSL_VERIFY_PEER | SSL_VERIFY_FAIL_IF_NO_PEER_CERT, NULL);
    SSL_CTX_set_cert_verify_callback(ctx, raw_ed25519, NULL);
    if (server) SSL_CTX_set_alpn_select_cb(ctx, select_ftll, NULL);
    else if (SSL_CTX_set_alpn_protos(ctx, alpn, sizeof(alpn)) != 0) goto done;
    s = server ? SSL_new_listener(ctx, 0) : SSL_new(ctx);
    if (!s) goto done;
    BIO *bio = BIO_new_dgram(fd, BIO_NOCLOSE);
    if (!bio) goto failed;
    SSL_set_bio(s, bio, bio);
    if (!SSL_set_blocking_mode(s, 0)) goto failed;
    if (server) {
        if (!SSL_listen(s)) goto failed;
    } else {
        if (!BIO_ADDR_rawmake(addr, len == 4 ? AF_INET : AF_INET6, ip, len, htons(port)) ||
            !SSL_set1_initial_peer_addr(s, addr) ||
            !SSL_set_default_stream_mode(s, SSL_DEFAULT_STREAM_MODE_NONE)) goto failed;
        SSL_set_connect_state(s);
    }
    goto done;
failed:
    SSL_free(s);
    s = NULL;
done:
    BIO_ADDR_free(addr);
    EVP_PKEY_free(key);
    SSL_CTX_free(ctx);
    return s;
}

SSL *ftll_ssl_accept_connection(SSL *listener) {
    SSL *s = SSL_accept_connection(listener, SSL_ACCEPT_CONNECTION_NO_BLOCK);
    if (s && (!SSL_set_blocking_mode(s, 0) ||
              !SSL_set_default_stream_mode(s, SSL_DEFAULT_STREAM_MODE_NONE))) {
        SSL_free(s);
        return NULL;
    }
    return s;
}

int ftll_ssl_remote(SSL *s, unsigned char *out, size_t len) {
    const unsigned char *selected = NULL;
    unsigned int n = 0;
    SSL_get0_alpn_selected(s, &selected, &n);
    EVP_PKEY *peer = SSL_get0_peer_rpk(s);
    return SSL_is_init_finished(s) && n == 6 && !memcmp(selected, alpn + 1, 6) &&
           SSL_get_negotiated_client_cert_type(s) == TLSEXT_cert_type_rpk &&
           SSL_get_negotiated_server_cert_type(s) == TLSEXT_cert_type_rpk &&
           peer && EVP_PKEY_is_a(peer, "ED25519") && len == 32 &&
           EVP_PKEY_get_raw_public_key(peer, out, &len) && len == 32;
}

SSL *ftll_ssl_stream(SSL *s, int accept) {
    return accept ? SSL_accept_stream(s, SSL_ACCEPT_STREAM_NO_BLOCK | SSL_ACCEPT_STREAM_BIDI)
                  : SSL_new_stream(s, SSL_STREAM_FLAG_NO_BLOCK);
}

int ftll_ssl_timeout(SSL *s) {
    struct timeval tv;
    int infinite = 0;
    if (!SSL_get_event_timeout(s, &tv, &infinite)) return -1;
    if (infinite || tv.tv_sec > 10) return 10000;
    return (int)(tv.tv_sec * 1000 + (tv.tv_usec + 999) / 1000);
}

int ftll_ssl_events(SSL *s) {
    return SSL_handle_events(s) ? ftll_ssl_timeout(s) : -1;
}

void ftll_ssl_refuse(SSL *s, const unsigned char *reason, size_t len) {
    char message[901];
    if (len > 900) return;
    memcpy(message, reason, len);
    message[len] = 0;
    SSL_SHUTDOWN_EX_ARGS args = {0x46540001, message};
    SSL_shutdown_ex(s, SSL_SHUTDOWN_FLAG_RAPID | SSL_SHUTDOWN_FLAG_NO_BLOCK, &args, sizeof(args));
}

size_t ftll_ssl_refusal(SSL *s, unsigned char *out, size_t cap) {
    SSL_CONN_CLOSE_INFO info = {0};
    if (SSL_get_conn_close_info(s, &info, sizeof(info)) != 1 ||
        info.error_code != 0x46540001 || !info.reason || info.reason_len > cap) return 0;
    memcpy(out, info.reason, info.reason_len);
    return info.reason_len;
}

// Route display only. Authentication always uses the TLS peer key.
size_t ftll_ssl_peer_address(SSL *s, unsigned char *out, size_t len) {
    if (len != 18) return 0;
    BIO_ADDR *addr = BIO_ADDR_new();
    size_t n = len - 2;
    if (addr && SSL_get_peer_addr(s, addr) && BIO_ADDR_rawaddress(addr, out + 2, &n)) {
        unsigned short port = BIO_ADDR_rawport(addr);
        memcpy(out, &port, 2);
    } else {
        n = 0;
    }
    BIO_ADDR_free(addr);
    return n;
}
