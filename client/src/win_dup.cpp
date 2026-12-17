// Screen capture for lives through the GPU (DXGI desktop duplication, Windows 8+).
//
// GDI (BitBlt) copies a 1440p screen in tens of milliseconds and often sees a black
// picture for games in fullscreen; desktop duplication hands over the frame the GPU
// already composed, in a millisecond or two. Called from Rust (stream.rs):
// s2m_dup_open / s2m_dup_grab / s2m_dup_close.

#include <windows.h>
#include <d3d11.h>
#include <dxgi1_2.h>
#include <cstring>
#include <cstdint>

#pragma comment(lib, "d3d11.lib")
#pragma comment(lib, "dxgi.lib")

namespace {

struct Dup {
    ID3D11Device* dev = nullptr;
    ID3D11DeviceContext* ctx = nullptr;
    IDXGIOutputDuplication* dup = nullptr;
    ID3D11Texture2D* staging = nullptr;
    UINT w = 0, h = 0;
    // a frame copied to `staging` that the caller couldn't take yet (buffer too small)
    bool pending = false;
};

template <class T> void release(T*& p) {
    if (p) {
        p->Release();
        p = nullptr;
    }
}

void release_all(Dup* d) {
    release(d->staging);
    release(d->dup);
    release(d->ctx);
    release(d->dev);
}

// staging -> dst, row by row (the GPU's rows may be padded)
int copy_out(Dup* d, unsigned char* dst, size_t cap, unsigned* w, unsigned* h) {
    *w = d->w;
    *h = d->h;
    size_t row = (size_t)d->w * 4;
    if (cap < row * d->h) {
        d->pending = true;
        return -2;
    }
    D3D11_MAPPED_SUBRESOURCE m;
    if (FAILED(d->ctx->Map(d->staging, 0, D3D11_MAP_READ, 0, &m))) return -1;
    const unsigned char* src = (const unsigned char*)m.pData;
    for (UINT y = 0; y < d->h; ++y) {
        memcpy(dst + y * row, src + (size_t)y * m.RowPitch, row);
    }
    d->ctx->Unmap(d->staging, 0);
    d->pending = false;
    return 1;
}

}  // namespace

extern "C" void* s2m_dup_open(void* hmonitor, int* err) {
    *err = 0;
    IDXGIFactory1* f = nullptr;
    HRESULT hr = CreateDXGIFactory1(__uuidof(IDXGIFactory1), (void**)&f);
    if (FAILED(hr)) {
        *err = (int)hr;
        return nullptr;
    }
    Dup* d = new Dup();
    IDXGIAdapter1* ad = nullptr;
    for (UINT i = 0; f->EnumAdapters1(i, &ad) != DXGI_ERROR_NOT_FOUND; ++i) {
        IDXGIOutput* out = nullptr;
        for (UINT j = 0; ad->EnumOutputs(j, &out) != DXGI_ERROR_NOT_FOUND; ++j) {
            DXGI_OUTPUT_DESC od;
            out->GetDesc(&od);
            if (od.Monitor == (HMONITOR)hmonitor) {
                D3D_FEATURE_LEVEL fl;
                hr = D3D11CreateDevice(ad, D3D_DRIVER_TYPE_UNKNOWN, nullptr, 0, nullptr, 0,
                                       D3D11_SDK_VERSION, &d->dev, &fl, &d->ctx);
                if (SUCCEEDED(hr)) {
                    IDXGIOutput1* o1 = nullptr;
                    hr = out->QueryInterface(__uuidof(IDXGIOutput1), (void**)&o1);
                    if (SUCCEEDED(hr)) {
                        hr = o1->DuplicateOutput(d->dev, &d->dup);
                        o1->Release();
                    }
                }
                out->Release();
                ad->Release();
                f->Release();
                if (!d->dup) {
                    *err = FAILED(hr) ? (int)hr : -1;
                    release_all(d);
                    delete d;
                    return nullptr;
                }
                return d;
            }
            out->Release();
        }
        ad->Release();
    }
    f->Release();
    delete d;
    *err = -2;  // monitor not found
    return nullptr;
}

// 1: a new picture in dst (BGRA), 0: the screen didn't change within timeout_ms,
// -1: lost (open again), -2: dst too small (w*h*4 needed, call again),
// -3: not an 8-bit BGRA screen
extern "C" int s2m_dup_grab(void* handle, unsigned char* dst, size_t cap, unsigned* w,
                            unsigned* h, unsigned timeout_ms) {
    Dup* d = (Dup*)handle;
    if (!d || !d->dup) return -1;
    if (d->pending) return copy_out(d, dst, cap, w, h);

    DXGI_OUTDUPL_FRAME_INFO info;
    IDXGIResource* res = nullptr;
    HRESULT hr = d->dup->AcquireNextFrame(timeout_ms, &info, &res);
    if (hr == DXGI_ERROR_WAIT_TIMEOUT) return 0;
    if (FAILED(hr)) return -1;
    ID3D11Texture2D* tex = nullptr;
    hr = res->QueryInterface(__uuidof(ID3D11Texture2D), (void**)&tex);
    res->Release();
    if (FAILED(hr)) {
        d->dup->ReleaseFrame();
        return -1;
    }
    D3D11_TEXTURE2D_DESC td;
    tex->GetDesc(&td);
    if (td.Format != DXGI_FORMAT_B8G8R8A8_UNORM && td.Format != DXGI_FORMAT_B8G8R8A8_UNORM_SRGB) {
        tex->Release();
        d->dup->ReleaseFrame();
        return -3;
    }
    if (!d->staging || td.Width != d->w || td.Height != d->h) {
        release(d->staging);
        D3D11_TEXTURE2D_DESC sd = td;
        sd.Usage = D3D11_USAGE_STAGING;
        sd.BindFlags = 0;
        sd.CPUAccessFlags = D3D11_CPU_ACCESS_READ;
        sd.MiscFlags = 0;
        sd.MipLevels = 1;
        sd.ArraySize = 1;
        sd.SampleDesc.Count = 1;
        sd.SampleDesc.Quality = 0;
        if (FAILED(d->dev->CreateTexture2D(&sd, nullptr, &d->staging))) {
            tex->Release();
            d->dup->ReleaseFrame();
            return -1;
        }
        d->w = td.Width;
        d->h = td.Height;
    }
    d->ctx->CopyResource(d->staging, tex);
    tex->Release();
    d->dup->ReleaseFrame();
    return copy_out(d, dst, cap, w, h);
}

extern "C" void s2m_dup_close(void* handle) {
    Dup* d = (Dup*)handle;
    if (!d) return;
    release_all(d);
    delete d;
}
