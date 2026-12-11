// System sound for screen sharing WITHOUT SPEAK2MUCH's own sound (Windows 10 2004+).
//
// Plain loopback records everything the speakers play, voices of the call included,
// so whoever watches a live would hear themselves. Windows can record every process
// except one ("process loopback", exclude mode): we exclude ourselves.
// Called from Rust (audio.rs): s2m_ploop_start / s2m_ploop_stop.

#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <audioclientactivationparams.h>
#include <atomic>
#include <thread>
#include <vector>

#pragma comment(lib, "mmdevapi.lib")
#pragma comment(lib, "ole32.lib")

typedef void (*s2m_ploop_cb)(const float* stereo, unsigned int frames, void* user);

namespace {

class Handler : public IActivateAudioInterfaceCompletionHandler, public IAgileObject {
    LONG refs = 1;
    HANDLE done;

public:
    explicit Handler(HANDLE e) : done(e) {}
    HRESULT STDMETHODCALLTYPE QueryInterface(REFIID riid, void** out) override {
        if (riid == __uuidof(IUnknown) || riid == __uuidof(IActivateAudioInterfaceCompletionHandler)) {
            *out = static_cast<IActivateAudioInterfaceCompletionHandler*>(this);
        } else if (riid == __uuidof(IAgileObject)) {
            *out = static_cast<IAgileObject*>(this);
        } else {
            *out = nullptr;
            return E_NOINTERFACE;
        }
        AddRef();
        return S_OK;
    }
    ULONG STDMETHODCALLTYPE AddRef() override { return InterlockedIncrement(&refs); }
    ULONG STDMETHODCALLTYPE Release() override {
        LONG r = InterlockedDecrement(&refs);
        if (r == 0) delete this;
        return r;
    }
    HRESULT STDMETHODCALLTYPE ActivateCompleted(IActivateAudioInterfaceAsyncOperation*) override {
        SetEvent(done);
        return S_OK;
    }
};

struct Capture {
    std::atomic<bool> stop{false};
    std::thread thread;
    s2m_ploop_cb cb = nullptr;
    void* user = nullptr;
    HANDLE ready = nullptr;
    HRESULT result = E_FAIL;
};

const UINT32 RATE = 48000;

void run(Capture* c) {
    HRESULT hr = CoInitializeEx(nullptr, COINIT_MULTITHREADED);
    bool com = SUCCEEDED(hr);

    AUDIOCLIENT_ACTIVATION_PARAMS ap = {};
    ap.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
    ap.ProcessLoopbackParams.TargetProcessId = GetCurrentProcessId();
    ap.ProcessLoopbackParams.ProcessLoopbackMode = PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE;
    PROPVARIANT pv = {};
    pv.vt = VT_BLOB;
    pv.blob.cbSize = sizeof(ap);
    pv.blob.pBlobData = reinterpret_cast<BYTE*>(&ap);

    HANDLE done = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    HANDLE packets = CreateEventW(nullptr, FALSE, FALSE, nullptr);
    Handler* handler = new Handler(done);
    IActivateAudioInterfaceAsyncOperation* op = nullptr;
    IAudioClient* client = nullptr;
    IAudioCaptureClient* capture = nullptr;

    hr = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, __uuidof(IAudioClient), &pv,
                                     handler, &op);
    if (SUCCEEDED(hr)) {
        if (WaitForSingleObject(done, 5000) != WAIT_OBJECT_0) {
            hr = E_FAIL;
        } else {
            HRESULT activated = E_FAIL;
            IUnknown* unk = nullptr;
            hr = op->GetActivateResult(&activated, &unk);
            if (SUCCEEDED(hr)) hr = activated;
            if (SUCCEEDED(hr) && unk) hr = unk->QueryInterface(IID_PPV_ARGS(&client));
            if (unk) unk->Release();
        }
        op->Release();
    }
    handler->Release();

    // process loopback has no mix format of its own: ask for 48 kHz 16-bit stereo
    WAVEFORMATEX wf = {};
    wf.wFormatTag = WAVE_FORMAT_PCM;
    wf.nChannels = 2;
    wf.nSamplesPerSec = RATE;
    wf.wBitsPerSample = 16;
    wf.nBlockAlign = 4;
    wf.nAvgBytesPerSec = RATE * 4;
    if (SUCCEEDED(hr))
        hr = client->Initialize(AUDCLNT_SHAREMODE_SHARED,
                                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK |
                                    AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                                200000, 0, &wf, nullptr);
    if (SUCCEEDED(hr)) hr = client->SetEventHandle(packets);
    if (SUCCEEDED(hr)) hr = client->GetService(IID_PPV_ARGS(&capture));
    if (SUCCEEDED(hr)) hr = client->Start();

    c->result = hr;
    SetEvent(c->ready);

    std::vector<float> buf;
    while (SUCCEEDED(hr) && !c->stop.load()) {
        if (WaitForSingleObject(packets, 200) != WAIT_OBJECT_0) continue;
        UINT32 next = 0;
        while (SUCCEEDED(capture->GetNextPacketSize(&next)) && next > 0) {
            BYTE* data = nullptr;
            UINT32 frames = 0;
            DWORD flags = 0;
            if (FAILED(capture->GetBuffer(&data, &frames, &flags, nullptr, nullptr))) break;
            buf.resize(static_cast<size_t>(frames) * 2);
            if (flags & AUDCLNT_BUFFERFLAGS_SILENT) {
                std::fill(buf.begin(), buf.end(), 0.0f);
            } else {
                const short* s = reinterpret_cast<const short*>(data);
                for (size_t i = 0; i < buf.size(); i++) buf[i] = s[i] / 32768.0f;
            }
            capture->ReleaseBuffer(frames);
            if (frames) c->cb(buf.data(), frames, c->user);
        }
    }

    if (client) client->Stop();
    if (capture) capture->Release();
    if (client) client->Release();
    CloseHandle(packets);
    CloseHandle(done);
    if (com) CoUninitialize();
}

}  // namespace

extern "C" void* s2m_ploop_start(s2m_ploop_cb cb, void* user, long* result) {
    Capture* c = new Capture();
    c->cb = cb;
    c->user = user;
    c->ready = CreateEventW(nullptr, TRUE, FALSE, nullptr);
    c->thread = std::thread(run, c);
    WaitForSingleObject(c->ready, 8000);
    *result = c->result;
    if (FAILED(c->result)) {
        c->stop = true;
        c->thread.join();
        CloseHandle(c->ready);
        delete c;
        return nullptr;
    }
    return c;
}

extern "C" void s2m_ploop_stop(void* p) {
    Capture* c = static_cast<Capture*>(p);
    if (!c) return;
    c->stop = true;
    if (c->thread.joinable()) c->thread.join();
    CloseHandle(c->ready);
    delete c;
}
