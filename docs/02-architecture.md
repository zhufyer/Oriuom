# معماری Oriuom

## پایپ‌لاین رندر
```
 Network ──► HTML Tokenizer ──► Tree Builder ──► DOM
    │              │ (preload scanner)              │
    ▼              ▼                                ▼
  Cache       Resource Loader              CSS Parser ─► Style (موازی)
                                                     │
                                                     ▼
                                     Layout (Block/Inline/Flex/Grid)
                                                     │
                                                     ▼
                                     Display List ─► Raster (GPU tiles)
                                                     │
                                                     ▼
                                     Compositor (نخ جدا) ─► صفحه‌نمایش
```

## تصمیم‌های کلیدی
| موضوع | تصمیم | دلیل |
|---|---|---|
| مدل حافظه‌ی DOM | آرنا + `NodeId(u32)` | بدون شمارش ارجاع، cache-friendly، حذف یکجا |
| رشته‌ها | interning اتم‌ها (نام تگ‌ها، صفت‌ها) | مقایسه O(1)، رم کمتر |
| استایل | موازی با rayon + style sharing | الهام از Stylo (Firefox) |
| Layout | درخت fragment تغییرناپذیر | layout افزایشی و موازی |
| گرافیک | wgpu | یک API برای Vulkan/Metal/DX12 |
| متن | rustybuzz + swash | shaping و raster فونت در Rust |
| شبکه | tokio + hyper + rustls + quinn | async، HTTP/2 و HTTP/3 |
| JS | ابتدا adapter با trait `ScriptEngine` | موتور قابل تعویض |
| IPC | حافظه‌ی مشترک + صف lock-free | کپی صفر |

## نخ‌ها در هر Renderer
- **Main:** DOM، JS، event loop
- **Style/Layout workers:** استخر rayon
- **Raster workers:** تولید tileها
- **Compositor:** اسکرول، انیمیشن transform/opacity، ارسال فریم

## مدل پردازه (فاز ۵)
```
 Browser Process (UI، مدیریت تب‌ها)
   ├── Network Process
   ├── GPU Process
   └── Renderer Process × N (یکی برای هر site، sandboxed)
```

## اصول کد
- `#![forbid(unsafe_code)]` پیش‌فرض در همه‌ی crateها، مگر base/paint/compositor با ممیزی.
- بدون `unwrap()` در مسیر تولید؛ خطاها با `thiserror`.
- هر crate بنچمارک criterion و fuzz target (cargo-fuzz) برای پارسرها دارد.
