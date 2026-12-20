<div align="center">

# AnnnTube

**Trình quản lý & phát video cục bộ chạy hoàn toàn trên máy (Local-first, không cần server)**  
*Tăng nét GPU thời gian thực · Nén AV1 đa phần cứng · Giao diện OTT hiện đại*

![Tauri](https://img.shields.io/badge/Tauri-v2-24C8D8?style=flat-square&logo=tauri&logoColor=white)
![Rust](https://img.shields.io/badge/Rust-2021-CE422B?style=flat-square&logo=rust&logoColor=white)
![React](https://img.shields.io/badge/React-19-61DAFB?style=flat-square&logo=react&logoColor=black)
![TypeScript](https://img.shields.io/badge/TypeScript-5.8-3178C6?style=flat-square&logo=typescript&logoColor=white)
![License](https://img.shields.io/badge/License-GPL--3.0-22C55E?style=flat-square)
![Platform](https://img.shields.io/badge/Platform-Windows%20%7C%20macOS%20%7C%20Linux-0078D6?style=flat-square)

</div>

---

## Giới thiệu

**AnnnTube** là ứng dụng desktop mã nguồn mở giúp tổ chức, phát và tối ưu dung lượng thư viện video/anime cá nhân ngay trên máy tính. Ứng dụng tự động thích ứng với nhiều cấu hình phần cứng khác nhau (NVIDIA, AMD, Intel hoặc CPU thuần) mà không cần cấu hình thủ công hay máy chủ bên ngoài.

---

## Tính năng chính

- **Quản lý thư viện & Nhập video an toàn**
  - Quét thư mục đa luồng, tự động tạo và lưu đệm ảnh thu nhỏ (thumbnail).
  - Chọn hoặc kéo-thả video (kèm phụ đề `.srt`/`.vtt`) để sao chép vào thư viện, tự đặt **Tiêu đề**, **Mô tả**, **Tags** phục vụ tìm kiếm.
  - Cây tìm kiếm cân bằng giữa **Trong máy** và các **Plugin**, gợi ý từ khóa tự động, tách riêng **Video dài** và **Shorts** (lướt dọc liên tục).
- **Chợ Extensions kiểu VS Code & Kiến trúc Gói mở rộng**
  - Quản lý nguồn phát, giao diện (`theme`) và gói ngôn ngữ (`language`) qua Chợ Extensions 2 cột (`Details · Features · Changelog`) kết nối với kho Registry mở (`annntube-extensions`).
  - Hỗ trợ phát trực tiếp lên tới **1080p** (kèm `✨ Nét` GPU), nguồn chỉ có âm thanh (SoundCloud), liên kết phiên đăng nhập trình duyệt riêng cho từng nền tảng (Facebook, TikTok, Bilibili, YouTube...), tự cài ngầm engine khi cần.
- **Tăng nét hình ảnh theo thời gian thực (`✨ Nét` — không tốn thêm ổ cứng)**
  - **Nhẹ / Mạnh**: Xử lý trực tiếp trên GPU qua WebGL2 (khử nhiễu, làm nét thích ứng, khử răng cưa và cân chỉnh màu sắc).
  - **Siêu nét**: Upscale bằng mạng nơ-ron Anime4K trên WebGPU; tự động chuyển về WebGL2 hoặc CSS filter nếu GPU/driver không hỗ trợ WebGPU.
- **Trình phát tối ưu trải nghiệm xem**
  - Thanh điều khiển tự ẩn khi không thao tác, hiện ảnh xem trước (preview) khi rê chuột trên thanh tiến trình.
  - Tự động ghi nhớ tiến độ xem, âm lượng và chế độ nét cho từng video.
- **Nén lưu trữ AV1 đa phần cứng**
  - Tự động phát hiện bộ mã hóa tối ưu trên máy: **NVIDIA NVENC** (`av1_nvenc`), **AMD AMF** (`av1_amf`), **Intel QSV** (`av1_qsv`), **Direct3D 12** (`av1_d3d12va`) hoặc dự phòng bằng **CPU** (`libsvtav1` / `libaom-av1`).
  - Chia đoạn xử lý hỗ trợ **Tạm dừng / Tiếp tục** và tự khôi phục khi tắt ứng dụng giữa chừng; tệp gốc được đưa vào Thùng rác để có thể khôi phục khi cần.
- **Giao diện, Đa ngôn ngữ & Quản lý dung lượng**
  - Hỗ trợ 5 giao diện gốc (3 Dark, 2 Light) cộng thêm **Theme Extension** cài từ Chợ Extensions, **Đa ngôn ngữ (`Tiếng Việt` / `English` + gói ngôn ngữ cộng đồng)** đổi tức thì, co giãn responsive tới kích thước cửa sổ nhỏ (`340×480`).
  - Mục **Cài đặt** tích hợp thống kê dung lượng, dọn cache thumbnail, dọn tệp tạm và xóa nhanh các video dung lượng lớn.

---

## Tương thích phần cứng

| Thành phần | Hỗ trợ GPU rời / tích hợp | Dự phòng (máy cũ / không hỗ trợ) |
|---|---|---|
| **Tăng nét Nhẹ / Mạnh** | Mọi GPU hỗ trợ WebGL2 (NVIDIA, AMD, Intel) | CSS filter |
| **Tăng nét Siêu nét** | GPU hỗ trợ WebGPU (D3D12 / Vulkan) | Tự động hạ về WebGL2 / CSS filter |
| **Nén video AV1** | `av1_nvenc` (RTX 40+), `av1_amf` (RX 7000+), `av1_qsv` (Intel Arc+), `av1_d3d12va` | CPU (`libsvtav1` / `libaom-av1`) |

---

## Cài đặt (Windows)

1. Tải trình cài đặt **`AnnnTube_0.2.0_x64-setup.exe`** tại mục **Releases**.
2. Chạy file cài đặt (đã tích hợp sẵn `ffmpeg` và `ffprobe`, không cần cài thêm công cụ ngoài).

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
| Nhấp đúp trái / phải / giữa | Lùi `10s` / Tiến `10s` / Toàn màn hình |

---

## Cấu trúc mã nguồn

```text
AnnnTube/
├── src/                        # Frontend (React 19 + TypeScript + Vite)
│   ├── App.tsx                 # Giao diện chính, thư viện, kéo-thả, phân trang
│   ├── api.ts                  # Giao tiếp Tauri IPC & lưu cấu hình
│   ├── theme.ts                # Hệ thống 5 Theme Mode (Dark / Light)
│   ├── webglCas.ts             # Bộ lọc WebGL2 thời gian thực
│   ├── webgpuAnime4k.ts        # Bộ lọc WebGPU Anime4K (tải theo nhu cầu)
│   ├── media/adapter.ts        # Chuẩn hóa MediaItem & Cây tìm kiếm cân bằng
│   └── components/
│       ├── Player.tsx          # Trình phát video, phụ đề CC, tập tiếp theo, phím tắt
│       ├── ShortsPlayer.tsx    # Trình phát Shorts dọc lướt liên tục
│       ├── ImportModal.tsx     # Nhập video kèm tiêu đề, mô tả, tags & phụ đề
│       ├── ExtensionsPanel.tsx # Quản lý Plugin đa nguồn & engine yt-dlp
│       ├── QueuePanel.tsx      # Hàng đợi nén AV1 (Tạm dừng / Tiếp tục / Hủy)
│       ├── SettingsPanel.tsx   # Cài đặt & quản lý dung lượng
│       └── Icons.tsx           # Bộ biểu tượng SVG
├── src-tauri/src/              # Backend (Rust + Tauri v2 + SQLite)
│   ├── lib.rs                  # Khởi tạo ứng dụng & đăng ký command
│   ├── db.rs                   # SQLite (tiến độ, lịch sử, metadata, cài đặt, tác vụ)
│   ├── server.rs               # HTTP Range server nội bộ, proxy CORS & phụ đề /sub
│   ├── scanner.rs              # Quét thư viện đa luồng, thumbnail & nhập tệp
│   ├── compress.rs             # Nén AV1 đa phần cứng hỗ trợ tạm dừng/khôi phục
│   ├── plugins/                # Hệ thống Plugin Adapter đa nguồn (Local, YT, FB, TT, Bili)
│   └── utils.rs                # Định vị FFmpeg & thực thi tiến trình nền
└── .github/workflows/          # CI đa nền tảng & đóng gói Release (Win/Mac/Linux)
```

---

## Build từ mã nguồn & Kiểm thử

### Yêu cầu
- **Node.js** `>= 20`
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
npm run build                                   # Kiểm tra TypeScript & build Vite
cargo test --manifest-path src-tauri/Cargo.toml # Chạy bộ unit test Rust
```

---

## Đóng góp & Giấy phép

Mọi đóng góp (Pull Request, báo lỗi, đề xuất tính năng hoặc plugin) đều được hoan nghênh.  
Dự án phát hành theo giấy phép [GPL-3.0](LICENSE).
