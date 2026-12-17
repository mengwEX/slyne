/* Windows SDK-only TCP SOCKS handshake prototype; no install/run side effects.
 * The signed callout supplies the original destination and redirect records.
 * Caller supplies an accepted loopback socket and an owned Mihomo SOCKS port.
 */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <windows.h>
#include <mstcpip.h>
#include <stdint.h>
#include <string.h>
#include <stdlib.h>

#define RELAY_WFP_CONTEXT_MAGIC 0x32574c52u
#define RELAY_WFP_CONTEXT_ABI 1u
#define RELAY_WFP_MAX_RECORDS (64u * 1024u)
typedef struct relay_original_destination {
    UINT32 magic;
    UINT16 abi;
    UINT16 port_network_order;
    UINT32 address_network_order;
    UINT32 reserved;
} relay_original_destination;

static int relay_send_all(SOCKET socket_value, const unsigned char *data, int size) {
    while (size > 0) {
        int count = send(socket_value, (const char*)data, size, 0);
        if (count <= 0) return 0;
        data += count;
        size -= count;
    }
    return 1;
}
static int relay_receive_all(SOCKET socket_value, unsigned char *data, int size) {
    while (size > 0) {
        int count = recv(socket_value, (char*)data, size, 0);
        if (count <= 0) return 0;
        data += count;
        size -= count;
    }
    return 1;
}

static BOOL relay_original_ok(const relay_original_destination *value) {
    UINT32 ip = ntohl(value->address_network_order);
    UINT16 port = ntohs(value->port_network_order);
    if (value->magic != RELAY_WFP_CONTEXT_MAGIC || value->abi != RELAY_WFP_CONTEXT_ABI ||
        value->reserved || !port || port == 53) return FALSE;
    /* Defense in depth: the callout must use the same exclusions before
     * redirect, so these destinations stay on their direct packet path. */
    switch ((ip >> 24) & 0xffu) {
      case 0: case 10: case 127: return FALSE;
      default: break;
    }
    if ((ip & 0xfff00000u) == 0xac100000u || (ip & 0xffff0000u) == 0xc0a80000u ||
        (ip & 0xffff0000u) == 0xa9fe0000u || (ip & 0xe0000000u) == 0xe0000000u) return FALSE;
    return TRUE;
}

static int relay_socks_connect(SOCKET upstream, const relay_original_destination *original) {
    const unsigned char greeting[] = {5, 1, 0};
    unsigned char reply[260] = {0};
    unsigned char request[10] = {5, 1, 0, 1};
    int trailing;
    if (!relay_send_all(upstream, greeting, sizeof(greeting)) ||
        !relay_receive_all(upstream, reply, 2) || reply[0] != 5 || reply[1] != 0) return 0;
    memcpy(request + 4, &original->address_network_order, 4);
    memcpy(request + 8, &original->port_network_order, 2);
    if (!relay_send_all(upstream, request, sizeof(request)) ||
        !relay_receive_all(upstream, reply, 4) || reply[0] != 5 || reply[1] != 0 || reply[2] != 0) return 0;
    switch (reply[3]) {
      case 1: trailing = 4 + 2; break;
      case 4: trailing = 16 + 2; break;
      case 3:
        if (!relay_receive_all(upstream, reply, 1) || !reply[0]) return 0;
        trailing = (int)reply[0] + 2; break;
      default: return 0;
    }
    return relay_receive_all(upstream, reply, trailing);
}

/* Returns a connected upstream socket; caller owns it and handles bounded,
 * backpressured bidirectional splicing and socket shutdown. Rejected input
 * (including an ordinary localhost connection without WFP metadata) cannot
 * select a remote target and does not cause an outbound request.
 */
SOCKET relay_wfp_connect_socks(SOCKET accepted, UINT16 socks_port) {
    struct sockaddr_in endpoint = {0};
    relay_original_destination original = {0};
    unsigned char *records;
    DWORD got = 0;
    int timeout = 5000;
    SOCKET upstream = INVALID_SOCKET;
    if (!socks_port || WSAIoctl(accepted, SIO_QUERY_WFP_CONNECTION_REDIRECT_CONTEXT,
        NULL, 0, &original, sizeof(original), &got, NULL, NULL) != 0 ||
        got != sizeof(original) || !relay_original_ok(&original)) return INVALID_SOCKET;

    records = (unsigned char*)malloc(RELAY_WFP_MAX_RECORDS);
    if (!records) return INVALID_SOCKET;
    if (WSAIoctl(accepted, SIO_QUERY_WFP_CONNECTION_REDIRECT_RECORDS, NULL, 0,
        records, RELAY_WFP_MAX_RECORDS, &got, NULL, NULL) != 0 || !got ||
        got > RELAY_WFP_MAX_RECORDS) goto fail;
    upstream = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (upstream == INVALID_SOCKET) goto fail;
    {
        DWORD ignored;
        if (WSAIoctl(upstream, SIO_SET_WFP_CONNECTION_REDIRECT_RECORDS, records,
                     got, NULL, 0, &ignored, NULL, NULL) != 0) goto fail;
    }
    endpoint.sin_family = AF_INET;
    endpoint.sin_port = htons(socks_port);
    endpoint.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    if (connect(upstream, (const struct sockaddr*)&endpoint, sizeof(endpoint)) == SOCKET_ERROR)
        goto fail;
    if (setsockopt(upstream, SOL_SOCKET, SO_RCVTIMEO, (const char*)&timeout, sizeof(timeout)) ||
        setsockopt(upstream, SOL_SOCKET, SO_SNDTIMEO, (const char*)&timeout, sizeof(timeout)) ||
        !relay_socks_connect(upstream, &original)) goto fail;
    timeout = 0;
    if (setsockopt(upstream, SOL_SOCKET, SO_RCVTIMEO, (const char*)&timeout, sizeof(timeout)) ||
        setsockopt(upstream, SOL_SOCKET, SO_SNDTIMEO, (const char*)&timeout, sizeof(timeout))) goto fail;
    free(records);
    return upstream;
fail:
    if (upstream != INVALID_SOCKET) closesocket(upstream);
    free(records);
    return INVALID_SOCKET;
}

#ifdef RELAY_BROKER_PROBE_TEST
int main(void) {
    WSADATA ws;
    SOCKET plain;
    int result = 0;
    if (WSAStartup(MAKEWORD(2,2), &ws)) return 20;
    plain = socket(AF_INET, SOCK_STREAM, IPPROTO_TCP);
    if (plain == INVALID_SOCKET) result = 21;
    else {
        SOCKET denied = relay_wfp_connect_socks(plain, 17891);
        if (denied != INVALID_SOCKET) { closesocket(denied); result = 22; }
        closesocket(plain);
    }
    WSACleanup();
    return result;
}
#endif
