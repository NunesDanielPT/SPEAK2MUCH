// NVIDIA: OpenGL windows shown through a DXGI swapchain ("Vulkan/OpenGL present method:
// Prefer layered on DXGI swapchain", the driver's default choice) flicker black while
// the screen is being captured. This sets "Prefer native" in the driver profile of
// speak2much.exe only, the way games set their own profile.
//
// Runs in a child process (speak2much.exe --nvidia-profile), so nothing here can take
// the app down. NVAPI is loaded at run time: no SDK, nothing to ship.

#include <windows.h>
#include <cstdint>
#include <cstring>

namespace {

typedef uint32_t NvU32;
typedef uint16_t NvU16;
typedef int NvStatus;
typedef void* NvSession;
typedef void* NvProfile;

const int UNI = 2048;  // NVAPI_UNICODE_STRING_MAX

struct NvBinary {
    NvU32 len;
    uint8_t data[4096];
};

struct NvSetting {  // NVDRS_SETTING_V1
    NvU32 version;
    NvU16 name[UNI];
    NvU32 id;
    NvU32 type;      // 0 = DWORD
    NvU32 location;  // 0 = this profile
    NvU32 isCurrentPredefined;
    NvU32 isPredefinedValid;
    union {
        NvU32 u32;
        NvBinary bin;
        NvU16 wsz[UNI];
    } predefined;
    union {
        NvU32 u32;
        NvBinary bin;
        NvU16 wsz[UNI];
    } current;
};

struct NvProfileInfo {  // NVDRS_PROFILE_V1
    NvU32 version;
    NvU16 name[UNI];
    NvU32 gpuSupport;
    NvU32 isPredefined;
    NvU32 numOfApps;
    NvU32 numOfSettings;
};

struct NvApp {  // NVDRS_APPLICATION_V1
    NvU32 version;
    NvU32 isPredefined;
    NvU16 appName[UNI];
    NvU16 friendlyName[UNI];
    NvU16 launcher[UNI];
};

template <class T> NvU32 ver(NvU32 v) { return (NvU32)sizeof(T) | (v << 16); }

void wcopy(NvU16* dst, const wchar_t* src) {
    int i = 0;
    for (; src[i] && i < UNI - 1; ++i) dst[i] = (NvU16)src[i];
    dst[i] = 0;
}

const NvU32 PRESENT_METHOD = 0x20D690F8;  // OGL_CPL_PREFER_DXPRESENT
const NvU32 PREFER_NATIVE = 0;            // ..._PREFER_DISABLED

typedef void* (*QueryFn)(NvU32);
typedef NvStatus (*InitFn)();
typedef NvStatus (*SessionFn)(NvSession*);
typedef NvStatus (*SessionOpFn)(NvSession);
typedef NvStatus (*FindAppFn)(NvSession, NvU16*, NvProfile*, NvApp*);
typedef NvStatus (*FindProfileFn)(NvSession, NvU16*, NvProfile*);
typedef NvStatus (*CreateProfileFn)(NvSession, NvProfileInfo*, NvProfile*);
typedef NvStatus (*CreateAppFn)(NvSession, NvProfile, NvApp*);
typedef NvStatus (*GetSettingFn)(NvSession, NvProfile, NvU32, NvSetting*);
typedef NvStatus (*SetSettingFn)(NvSession, NvProfile, NvSetting*);

}  // namespace

// 0: no NVIDIA driver, 1: set now, 2: was already set, <0: a step failed
// (-100 - step, or the NVAPI status of the failing call)
extern "C" int s2m_nv_present_native(const wchar_t* exe, const wchar_t* profile_name) {
    HMODULE lib = LoadLibraryW(L"nvapi64.dll");
    if (!lib) return 0;
    QueryFn q = (QueryFn)GetProcAddress(lib, "nvapi_QueryInterface");
    if (!q) return -101;
    InitFn init = (InitFn)q(0x0150E828);
    SessionFn create_session = (SessionFn)q(0x0694D52E);
    SessionOpFn destroy_session = (SessionOpFn)q(0xDAD9CFF8);
    SessionOpFn load = (SessionOpFn)q(0x375DBD6B);
    SessionOpFn save = (SessionOpFn)q(0xFCBC7E14);
    FindAppFn find_app = (FindAppFn)q(0xEEE566B2);
    FindProfileFn find_profile = (FindProfileFn)q(0x7E4A9A0B);
    CreateProfileFn create_profile = (CreateProfileFn)q(0xCC176068);
    CreateAppFn create_app = (CreateAppFn)q(0x4347A9DE);
    GetSettingFn get_setting = (GetSettingFn)q(0x73BF8338);
    SetSettingFn set_setting = (SetSettingFn)q(0x577DD202);
    if (!init || !create_session || !destroy_session || !load || !save || !find_app ||
        !find_profile || !create_profile || !create_app || !get_setting || !set_setting)
        return -102;
    NvStatus st = init();
    if (st != 0) return st < 0 ? st : -103;

    NvSession s = nullptr;
    if ((st = create_session(&s)) != 0) return st < 0 ? st : -104;
    int result = 1;
    do {
        if ((st = load(s)) != 0) { result = st < 0 ? st : -105; break; }

        static NvU16 name[UNI];
        wcopy(name, exe);
        NvProfile prof = nullptr;
        static NvApp app;
        memset(&app, 0, sizeof app);
        app.version = ver<NvApp>(1);
        st = find_app(s, name, &prof, &app);
        if (st != 0 || !prof) {
            // our own profile, with speak2much.exe in it
            static NvU16 pname[UNI];
            wcopy(pname, profile_name);
            if (find_profile(s, pname, &prof) != 0 || !prof) {
                static NvProfileInfo info;
                memset(&info, 0, sizeof info);
                info.version = ver<NvProfileInfo>(1);
                wcopy(info.name, profile_name);
                if ((st = create_profile(s, &info, &prof)) != 0 || !prof) {
                    result = st < 0 ? st : -106;
                    break;
                }
            }
            memset(&app, 0, sizeof app);
            app.version = ver<NvApp>(1);
            wcopy(app.appName, exe);
            wcopy(app.friendlyName, profile_name);
            if ((st = create_app(s, prof, &app)) != 0) {
                result = st < 0 ? st : -107;
                break;
            }
        }

        static NvSetting cur;
        memset(&cur, 0, sizeof cur);
        cur.version = ver<NvSetting>(1);
        if (get_setting(s, prof, PRESENT_METHOD, &cur) == 0 && cur.location == 0 &&
            cur.current.u32 == PREFER_NATIVE) {
            result = 2;
            break;
        }
        static NvSetting set;
        memset(&set, 0, sizeof set);
        set.version = ver<NvSetting>(1);
        set.id = PRESENT_METHOD;
        set.type = 0;
        set.current.u32 = PREFER_NATIVE;
        if ((st = set_setting(s, prof, &set)) != 0) { result = st < 0 ? st : -108; break; }
        if ((st = save(s)) != 0) { result = st < 0 ? st : -109; break; }
    } while (false);
    destroy_session(s);
    return result;
}
