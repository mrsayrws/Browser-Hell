# Browser-Hell

متصفح سطح مكتب خفيف لنظام Windows مبني بـ **Rust + Tao/Wry + WebView2** — واجهة داكنة احترافية، وتبويبات، وسجل، ومفضّلة، وتنزيلات، وإعدادات، مع تركيز على استهلاك أقل للذاكرة والمعالج.

<p align="center">
  <img src="docs/assets/screenshot-home.png" alt="Browser-Hell home" width="900">
</p>

## لقطات

| الصفحة الرئيسية | الإعدادات |
|---|---|
| ![Home](docs/assets/screenshot-home.png) | ![Settings](docs/assets/screenshot-settings.png) |

| السجل | حول |
|---|---|
| ![History](docs/assets/screenshot-history.png) | ![About](docs/assets/screenshot-about.png) |

## ما الذي يميّزه

- واجهة احترافية داكنة (Chrome-like shell) مع تبويبات وعنوان ذكي.
- صفحات داخلية: `hell://newtab`, `hell://settings`, `hell://history`, `hell://bookmarks`, `hell://downloads`, `hell://about`.
- بحث/تنقل من شريط العنوان، مفضّلة، سجل، تنزيلات، واستعادة جلسة.
- تحسينات أداء:
  - بيئة WebView2 مشتركة لكل التبويبات.
  - استعادة كسولة للتبويبات (لا يُحمَّل التبويب إلا عند فتحه).
  - خفض مستوى ذاكرة WebView2 للتبويبات المخفية.
  - تجميع تحديثات الواجهة وحفظ الملف الشخصي بتأخير ذكي.

## التشغيل محليًا

```powershell
cargo build --release
.\target\release\browser-hell.exe
```

المتطلبات: Windows + WebView2 Runtime + Rust toolchain.

## الموقع

الصفحة التعريفية داخل المجلد [`docs/`](docs/index.html) (جاهزة للنشر عبر GitHub Pages).

## المصمم

تم تصميم هذا المشروع بواسطة **[mrsayrws](https://github.com/mrsayrws) (المصري)**.
