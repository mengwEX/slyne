/* Windows SDK only. This prototype is deliberately not installed or invoked by Relay RS.
 * Build: cl /nologo /W4 /std:c11 /c backend-wfp.c
 * Exact executable capture is applied only by a signed, ready WFP kernel callout.
 */
#define WIN32_LEAN_AND_MEAN
#include <winsock2.h>
#include <windows.h>
#include <winioctl.h>
#include <fwpmu.h>
#include <stdint.h>
#include <stdlib.h>
#include <wchar.h>
#include <initguid.h>

DEFINE_GUID(RELAY_WFP_SUBLAYER,
    0x55f813df,0xf034,0x4ebb,0xa3,0x6f,0xab,0xfd,0x84,0xeb,0xc7,0x8a);
DEFINE_GUID(RELAY_WFP_CONNECT_V4,
    0xa6cefe70,0x47e1,0x4c76,0x92,0x1e,0x58,0xa0,0x2f,0x42,0xb1,0xac);

#define RELAY_WFP_ABI 1u
#define RELAY_WFP_CAP_TCP_V4 1u
#define RELAY_WFP_MAX_APPS 128u
#define RELAY_WFP_QUERY CTL_CODE(FILE_DEVICE_UNKNOWN,0x880,METHOD_BUFFERED,FILE_READ_ACCESS)

/* Driver handshake must affirm broker PID and port under an authenticated
 * control session; receiving an arbitrary loopback response isn't readiness.
 * Does NOT start the driver, alter boot flags, or install a kernel service. */
typedef struct relay_wfp_ready {
    UINT32 abi;
    UINT32 caps;
    UINT32 owner_pid;
    UINT32 broker_port;
} relay_wfp_ready;

typedef struct relay_wfp_engine {
    HANDLE engine;
    HANDLE device;
    UINT32 owner_pid;
    UINT32 broker_port;
    UINT64 revision;
    UINT32 count;
    UINT64 filter_ids[RELAY_WFP_MAX_APPS];
} relay_wfp_engine;

static DWORD relay_wfp_check_ready(HANDLE h, UINT32 owner_pid, UINT32 broker_port) {
    DWORD got = 0;
    relay_wfp_ready value = {0};
    if (!DeviceIoControl(h, RELAY_WFP_QUERY, NULL, 0, &value, sizeof(value), &got, NULL))
        return GetLastError();
    if (got != sizeof(value) || value.abi != RELAY_WFP_ABI ||
        !(value.caps & RELAY_WFP_CAP_TCP_V4) ||
        value.owner_pid != owner_pid || value.broker_port != broker_port)
        return ERROR_REVISION_MISMATCH;
    return ERROR_SUCCESS;
}

static BOOL relay_wfp_path_ok(const WCHAR *path) {
    const WCHAR *p, *suffix;
    size_t n;
    if (!path) return FALSE;
    n = wcslen(path);
    if (n < 8 || n >= 32767 || path[1] != L':' || path[2] != L'\\' ||
        !((path[0] >= L'A' && path[0] <= L'Z') || (path[0] >= L'a' && path[0] <= L'z')))
        return FALSE;
    suffix = path + n - 4;
    if (_wcsicmp(suffix, L".exe") != 0) return FALSE;
    for (p = path + 3; *p; ++p) {
        if (*p < 0x20 || wcschr(L"*?<>|\":/", *p)) return FALSE;
        if (p[-1] == L'\\' &&
            ((p[0] == L'.' && p[1] == L'\\') ||
             (p[0] == L'.' && p[1] == L'.' && p[2] == L'\\'))) return FALSE;
    }
    return TRUE;
}

void relay_wfp_close(relay_wfp_engine *s) {
    if (!s) return;
    /* FWPM_SESSION_FLAG_DYNAMIC makes BFE remove our filters and callout even
       on abnormal exit. Never delete persistent or other sessions' objects. */
    if (s->engine) FwpmEngineClose0(s->engine);
    if (s->device != INVALID_HANDLE_VALUE && s->device) CloseHandle(s->device);
    ZeroMemory(s, sizeof(*s));
}

DWORD relay_wfp_open(relay_wfp_engine *s, UINT32 broker_port) {
    DWORD status;
    FWPM_SESSION0 session = {0};
    FWPM_SUBLAYER0 sublayer = {0};
    FWPM_CALLOUT0 callout = {0};
    if (!s || s->engine || s->device || !broker_port || broker_port > 65535)
        return ERROR_INVALID_PARAMETER;
    s->owner_pid = GetCurrentProcessId();
    s->broker_port = broker_port;
    s->device = CreateFileW(L"\\\\.\\RelayRsWfp", GENERIC_READ, 0, NULL, OPEN_EXISTING,
                             FILE_ATTRIBUTE_NORMAL, NULL);
    if (s->device == INVALID_HANDLE_VALUE) {
        status = GetLastError();
        relay_wfp_close(s);
        return status; /* No signed driver / no permission. Do not silently fall back. */
    }
    status = relay_wfp_check_ready(s->device, s->owner_pid, broker_port);
    if (status) goto fail;
    session.displayData.name = L"Relay RS dynamic app routing";
    session.flags = FWPM_SESSION_FLAG_DYNAMIC;
    session.txnWaitTimeoutInMSec = 5000;
    status = FwpmEngineOpen0(NULL, RPC_C_AUTHN_WINNT, NULL, &session, &s->engine);
    if (status) goto fail;
    status = FwpmTransactionBegin0(s->engine, 0);
    if (status) goto fail;
    sublayer.subLayerKey = RELAY_WFP_SUBLAYER;
    sublayer.displayData.name = L"Relay RS strict TCP app routing";
    sublayer.weight = 0x100;
    callout.calloutKey = RELAY_WFP_CONNECT_V4;
    callout.displayData.name = L"Relay RS TCP IPv4 connect redirect";
    callout.applicableLayer = FWPM_LAYER_ALE_CONNECT_REDIRECT_V4;
    status = FwpmSubLayerAdd0(s->engine, &sublayer, NULL);
    if (!status) status = FwpmCalloutAdd0(s->engine, &callout, NULL, NULL);
    if (!status) status = FwpmTransactionCommit0(s->engine);
    if (!status) return ERROR_SUCCESS;
    FwpmTransactionAbort0(s->engine);
fail:
    relay_wfp_close(s);
    return status;
}

/* replace() is the single-writer service API. Preflight resolves all paths
 * before entering the transaction. Old IDs/revision survive any rejection.
 * The caller receives the revision only after commit succeeds.
 */
DWORD relay_wfp_replace(
    relay_wfp_engine *s, UINT64 revision, const WCHAR * const *paths,
    UINT32 n, UINT64 *committed
) {
    FWP_BYTE_BLOB *ids[RELAY_WFP_MAX_APPS] = {0};
    UINT64 next[RELAY_WFP_MAX_APPS] = {0};
    DWORD status;
    UINT32 i;
    if (!s || !s->engine || !committed || n > RELAY_WFP_MAX_APPS ||
        (n > 0 && !paths) || revision <= s->revision) return ERROR_INVALID_PARAMETER;
    *committed = s->revision;
    status = relay_wfp_check_ready(s->device, s->owner_pid, s->broker_port);
    if (status) return status;
    for (i = 0; i < n; ++i) {
        if (!relay_wfp_path_ok(paths[i])) { status = ERROR_INVALID_NAME; goto done; }
        status = FwpmGetAppIdFromFileName0(paths[i], &ids[i]);
        if (status) goto done;
    }
    status = FwpmTransactionBegin0(s->engine, 0);
    if (status) goto done;
    for (i = 0; i < s->count; ++i) {
        status = FwpmFilterDeleteById0(s->engine, s->filter_ids[i]);
        if (status) goto abort;
    }
    for (i = 0; i < n; ++i) {
        FWPM_FILTER0 filter = {0};
        FWPM_FILTER_CONDITION0 condition[2] = {0};
        filter.displayData.name = L"Relay RS explicitly selected executable";
        filter.layerKey = FWPM_LAYER_ALE_CONNECT_REDIRECT_V4;
        filter.subLayerKey = RELAY_WFP_SUBLAYER;
        filter.weight.type = FWP_EMPTY;
        filter.action.type = FWP_ACTION_CALLOUT_TERMINATING;
        filter.action.calloutKey = RELAY_WFP_CONNECT_V4;
        filter.flags = FWPM_FILTER_FLAG_PERMIT_IF_CALLOUT_UNREGISTERED;
        filter.numFilterConditions = ARRAYSIZE(condition);
        filter.filterCondition = condition;
        condition[0].fieldKey = FWPM_CONDITION_ALE_APP_ID;
        condition[0].matchType = FWP_MATCH_EQUAL;
        condition[0].conditionValue.type = FWP_BYTE_BLOB_TYPE;
        condition[0].conditionValue.byteBlob = ids[i];
        condition[1].fieldKey = FWPM_CONDITION_IP_PROTOCOL;
        condition[1].matchType = FWP_MATCH_EQUAL;
        condition[1].conditionValue.type = FWP_UINT8;
        condition[1].conditionValue.uint8 = IPPROTO_TCP;
        status = FwpmFilterAdd0(s->engine, &filter, NULL, &next[i]);
        if (status) goto abort;
    }
    status = FwpmTransactionCommit0(s->engine);
    if (status) goto abort;
    CopyMemory(s->filter_ids, next, n * sizeof(next[0]));
    s->count = n;
    s->revision = revision;
    *committed = revision;
    goto done;
abort:
    FwpmTransactionAbort0(s->engine);
done:
    for (i = 0; i < n; ++i) if (ids[i]) FwpmFreeMemory0((void**)&ids[i]);
    return status;
}

#ifdef RELAY_WFP_PROBE_TEST
/* No driver, admin access, BFE change, or network required for this fixture. */
int wmain(int argc, WCHAR **argv) {
    FWP_BYTE_BLOB *app = NULL;
    DWORD status;
    if (!relay_wfp_path_ok(L"C:\\Apps\\Example.exe") ||
        relay_wfp_path_ok(L"C:\\Apps\\*.exe") ||
        relay_wfp_path_ok(L"C:\\Apps\\..\\app.exe") ||
        relay_wfp_path_ok(L"relative.exe") || argc != 2)
        return 10;
    status = FwpmGetAppIdFromFileName0(argv[1], &app);
    if (status || !app || !app->size) return 11;
    FwpmFreeMemory0((void**)&app);
    return 0;
}
#endif
