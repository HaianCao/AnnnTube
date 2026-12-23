<div align="center">

# AnnnTube

**Chỗ xem video của riêng bạn trên máy tính: nguồn trực tuyến và phim trong máy ở cùng một chỗ**  
*Thêm nguồn bằng extension · Xem tiếp chỗ dở · Shorts · Cửa sổ nhỏ luôn nổi · Hình tự nét · Dữ liệu nằm trên máy bạn*

![Tauri](https://img.shields.io/badge/Tauri-v2-24C8D8?style=flat-square&logo=tauri&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-2021-CE422B?style=flat-square&logo=rust&logoColor=white)
![React](https://img.shields.io/badge/React-19-61DAFB?style=flat-square&logo=react&logoColor=black)
![TypeScript](https://img.shields.io/badge/TypeScript-5.8-3178C6?style=flat-square&logo=typescript&logoColor=white)
![License](https://img.shields.io/badge/License-GPL--3.0-22C55E?style=flat-square)
![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-0078D6?style=flat-square)

</div>

> **English**: AnnnTube is a desktop video player (Windows, macOS, Linux) for online sources and your own files in one place. [Extensions](https://github.com/HaianCao/annntube-extensions) add sources, themes and languages. It resumes where you stopped, plays Shorts, shrinks to a small window above other apps, sharpens the picture to suit your computer and compresses files to AV1. Your history and library stay on your computer. The interface is in Vietnamese and English. See [CONTRIBUTING](CONTRIBUTING.md) to build it.

---

## Giới thiệu

**AnnnTube** là ứng dụng desktop mã nguồn mở để xem video từ nhiều nguồn trực tuyến và video của bạn trong cùng một thư viện, có gợi ý, lịch sử và xem tiếp. Lần đầu mở, ứng dụng hướng dẫn từng bước: thêm nguồn, xem video, lướt Shorts, tải về. Ứng dụng tự động thích ứng với nhiều cấu hình phần cứng khác nhau (NVIDIA, AMD, Intel hoặc CPU thuần) mà không cần cấu hình thủ công hay máy chủ bên ngoài.

---

## Tính năng chính

- **Quản lý thư viện & Nhập video an toàn**
  - Quét thư mục đa luồng, tự động tạo và lưu đệm ảnh thu nhỏ (thumbnail).
  - Chọn hoặc kéo-thả video (kèm phụ đề `.srt`/`.vtt`) để sao chép vào thư viện, tự đặt **Tiêu đề**, **Mô tả**, **Tags** phục vụ tìm kiếm.
  - Cây tìm kiếm cân bằng giữa **Trong máy** và các **Extension**, gợi ý từ khóa tự động, tách riêng **Video dài** và **Shorts** (lướt dọc liên tục).
- **Chợ Extensions kiểu VS Code & Kiến trúc Gói mở rộng**
  - Quản lý nguồn phát, giao diện (`theme`) và gói ngôn ngữ (`language`) qua Chợ Extensions 2 cột (`Details · Features · Changelog`) kết nối với kho Registry mở (`annntube-extensions`).
  - Bản thân ứng dụng không gắn với trang nào: mỗi nguồn trực tuyến là một extension khai báo (qua `yt-dlp`) hoặc viết bằng JavaScript chạy trong sandbox, chỉ truy cập được các tên miền đã khai báo.
  - Kho mặc định được ký số; ứng dụng từ chối danh sách bị sửa đổi.
  - Tải từng video qua hàng đợi, có tiến trình và kiểm tra dung lượng ổ trước khi tải.
- **Trình phát tối ưu trải nghiệm xem**
  - Quay lại, tìm kiếm hay chuyển trang thì video **chạy tiếp ở góc**, bấm vào để mở lại hoặc tắt đi.
  - **Cửa sổ nhỏ** luôn nổi trên các ứng dụng khác, cho cả video lẫn Shorts, kéo và đổi cỡ như cửa sổ thường.
  - Thanh điều khiển tự ẩn khi không thao tác, hiện ảnh xem trước (preview) khi rê chuột trên thanh tiến trình.
  - Tự động ghi nhớ chỗ đang xem của từng video, cùng âm lượng và chế độ nét.
- **Tăng nét hình ảnh theo thời gian thực (`✨ Nét` — không tốn thêm ổ cứng)**
  - **Tự động** (mặc định): bắt đầu ở mức cao nhất, tự hạ dần nếu máy không theo kịp và nhớ mức hợp với từng cỡ video. Video trên 1440p giữ nguyên bản. Áp dụng cho cả Shorts.
  - **Nhẹ / Mạnh**: Xử lý trực tiếp trên GPU qua WebGL2 (khử nhiễu, làm nét thích ứng, khử răng cưa và cân chỉnh màu sắc).
  - **Siêu nét**: Upscale bằng mạng nơ-ron Anime4K trên WebGPU; tự động chuyển về WebGL2 hoặc CSS filter nếu GPU/driver không hỗ trợ WebGPU.
- **Nén lưu trữ AV1 đa phần cứng**
  - Tự động phát hiện bộ mã hóa tối ưu trên máy: **NVIDIA NVENC** (`av1_nvenc`), **AMD AMF** (`av1_amf`), **Intel QSV** (`av1_qsv`), **Direct3D 12** (`av1_d3d12va`) hoặc dự phòng bằng **CPU** (`libsvtav1` / `libaom-av1`).
  - Chia đoạn xử lý hỗ trợ **Tạm dừng / Tiếp tục** và tự khôi phục khi tắt ứng dụng giữa chừng; tệp gốc được đưa vào Thùng rác để có thể khôi phục khi cần.
- **Giao diện, Đa ngôn ngữ & Quản lý dung lượng**
  - Hỗ trợ 5 giao diện gốc (3 Dark, 2 Light) cộng thêm **Theme Extension** cài từ Chợ Extensions, **Đa ngôn ngữ (`Tiếng Việt` / `English` + gói ngôn ngữ cộng đồng)** đổi tức thì, co giãn responsive tới kích thước cửa sổ nhỏ (`320×180`).
  - Mục **Cài đặt** tích hợp thống kê dung lượng, dọn cache thumbnail, dọn tệp tạm và xóa nhanh các video dung lượng lớn.

---

## Tương thích phần cứng

| Thành phần | Hỗ trợ GPU rời / tích hợp | Dự phòng (máy cũ / không hỗ trợ) |
|---|---|---|
| **Tăng nét Nhẹ / Mạnh** | Mọi GPU hỗ trợ WebGL2 (NVIDIA, AMD, Intel) | CSS filter |
| **Tăng nét Siêu nét** | GPU hỗ trợ WebGPU (D3D12 / Vulkan) | Tự động hạ về WebGL2 / CSS filter |
| **Nén video AV1** | `av1_nvenc` (RTX 40+), `av1_amf` (RX 7000+), `av1_qsv` (Intel Arc+), `av1_d3d12va` | CPU (`libsvtav1` / `libaom-av1`) |

---

## Cài đặt

Tải bản mới nhất tại mục [Releases](https://github.com/HaianCao/AnnnTube/releases). `ffmpeg` và `ffprobe` đi kèm mọi bộ cài.

| Hệ điều hành | Tệp | Cập nhật |
|---|---|---|
| Windows 10/11 (x64) | `.exe` | Ngay trong ứng dụng |
| macOS (Intel & Apple Silicon) | `.dmg` | Tải bản mới từ Releases |
| Linux (x86_64) | `.AppImage`, `.deb`, `.rpm` | Tải bản mới từ Releases |

Bộ cài chưa có chứng chỉ ký mã của Windows / Apple, nên hệ điều hành có thể cảnh báo ở lần mở đầu tiên.

---

## Phím tắt trình phát

| Phím / Thao tác | Chức năng |
|---|---|
| `Space` / `K` | Phát / Tạm dừng |
| `J` / `L` | Lùi / Tiến `10s` |
| `←` / `→` | Lùi / Tiến `5s` |
| `0` – `9` | Nhảy tới `0%` – `90%` thời lượng |
| `↑` / `↓` | Tăng / Giảm âm lượng `5%` |
| `M` | Tắt / Bật tiếng |
| `F` | Toàn màn hình |
| `I` | Cửa sổ nhỏ luôn nổi trên cùng (bật / tắt) |
| `Esc` | Đóng bảng cài đặt / Thoát cửa sổ nhỏ hoặc chế độ đầy cửa sổ |
| Nhấp đúp trái / phải / giữa | Lùi `10s` / Tiến `10s` / Toàn màn hình |

Trong **Shorts**: `↓` / `J` sang video sau, `↑` / `K` về video trước, `Space` phát / tạm dừng, `Esc` đóng.

---

## Cấu trúc mã nguồn

```text
AnnnTube/
├── src/                     # Giao diện (React 19 + TypeScript + Vite)
│   ├── App.tsx              # Khung ứng dụng, thư viện, điều hướng
│   ├── api.ts               # Mọi lệnh gọi sang Rust
│   ├── i18n.ts              # Chuỗi tiếng Việt / tiếng Anh, gói ngôn ngữ
│   ├── prefs.ts, theme.ts   # Tùy chọn đã lưu, giao diện màu
│   ├── webglCas.ts, webgpuAnime4k.ts  # Tăng nét bằng GPU
│   ├── media/               # Đưa video trong máy và trực tuyến về một dạng
│   ├── hooks/               # Tìm kiếm, đề xuất, kênh & danh sách phát
│   ├── components/          # Trình phát, Shorts, extension, hàng đợi, cài đặt…
│   └── __tests__/           # Kiểm thử logic và giao diện (backend giả)
├── src-tauri/src/           # Lõi (Rust + Tauri v2 + SQLite)
│   ├── lib.rs               # Khởi tạo & đăng ký lệnh
│   ├── db.rs                # Tiến độ, lịch sử, metadata, cài đặt
│   ├── scanner.rs           # Quét thư viện, nhập & xóa tệp
│   ├── server.rs            # Máy chủ nội bộ 127.0.0.1: Range, proxy, phụ đề
│   ├── compress/            # Nén AV1: chọn bộ mã hóa, tiến trình, tạm dừng
│   ├── plugins/             # Extension: registry, yt-dlp, JS, tải về, đề xuất
│   ├── platform/            # Phần riêng của từng hệ điều hành
│   └── updater.rs           # Cập nhật có chữ ký
├── scripts/                 # Phiên bản, chuỗi dịch, thông báo cập nhật
└── .github/workflows/       # CI & đóng gói phát hành
```

---

## Build từ mã nguồn & Kiểm thử

### Yêu cầu
- **Node.js** `>= 22.13`
- **Rust** toolchain (`stable`)
- **FFmpeg & FFprobe**: cài sẵn trong `PATH`, hoặc đặt vào `src-tauri/binaries/` khi đóng gói installer.

### Lệnh phát triển
```bash
npm install
npm run tauri dev       # Chạy ứng dụng ở chế độ phát triển
npm run tauri build     # Đóng gói bản phát hành & installer
```

### Kiểm thử & Kiểm tra kiểu
```bash
npm run typecheck && npm run lint && npm test   # Kiểu, quy tắc mã, kiểm thử giao diện
npm run build                                   # Build giao diện
cargo test --manifest-path src-tauri/Cargo.toml # Kiểm thử Rust
```

---

## Đóng góp & Giấy phép

Mọi đóng góp (Pull Request, báo lỗi, đề xuất tính năng hoặc plugin) đều được hoan nghênh: xem [CONTRIBUTING.md](CONTRIBUTING.md). Lỗ hổng bảo mật xin báo theo [SECURITY.md](SECURITY.md); thay đổi từng bản ở [CHANGELOG.md](CHANGELOG.md).  
Dự án phát hành theo giấy phép [GPL-3.0](LICENSE).
