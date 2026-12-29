// Exercise the actual TLS constructor with a private in-memory trust store and clock.
// Neither test certificates nor clock controls are exposed to the Blood runtime.
#include "../openssl.c"
#include <assert.h>
#include <fcntl.h>
#include <sys/socket.h>
#include <unistd.h>

static void handshake(const char *host, int trust, int expired, long expected) {
    unsigned char der[4096], key[4096];
    unsigned int dn, kn;
    assert(ftll_ssl_generate(NULL, 0, der, sizeof der, key, sizeof key, &dn, &kn));
    int fd[2], missing;
    assert(socketpair(AF_UNIX, SOCK_STREAM, 0, fd) == 0);
    for (int i = 0; i < 2; ++i) assert(fcntl(fd[i], F_SETFL, O_NONBLOCK) == 0);
    SSL *server = ftll_ssl_new(fd[0], 1, der, dn, key, kn);
    SSL *client = ftll_ssl_relay(fd[1], (const unsigned char *)host, strlen(host), 0, &missing);
    assert(client && server && !missing);
    if (trust) {
        X509 *leaf = SSL_get_certificate(server);
        assert(X509_STORE_add_cert(SSL_CTX_get_cert_store(SSL_get_SSL_CTX(client)), leaf));
    }
    if (expired) X509_VERIFY_PARAM_set_time(SSL_get0_param(client), time(NULL) + 315361000);
    int rc = 0;
    for (int i = 0; i < 32; ++i) {
        rc = ftll_ssl_step(client);
        if (rc == 1 || rc == -1) break;
        assert(ftll_ssl_step(server) != -1);
    }
    assert(rc == (expected == X509_V_OK ? 1 : -1));
    assert(SSL_get_verify_result(client) == expected);
    SSL_free(client);
    SSL_free(server);
    close(fd[0]);
    close(fd[1]);
}

int main(void) {
    handshake("ftll-commander", 1, 0, X509_V_OK);
    handshake("ftll-commander", 0, 0, X509_V_ERR_DEPTH_ZERO_SELF_SIGNED_CERT);
    handshake("wrong.example", 1, 0, X509_V_ERR_HOSTNAME_MISMATCH);
    handshake("ftll-commander", 1, 1, X509_V_ERR_CERT_HAS_EXPIRED);
}
