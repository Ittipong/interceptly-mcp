# รายงาน: เปลี่ยนชื่อเป็น Interceptly (4 ธ.ค. 2026)

Branch `Ittipong/rename-to-interceptly-release` push ขึ้น origin แล้ว (ไม่เปิด PR) · 5 commit ต่อจาก origin/main `75be6e4`

## สิ่งที่ยังไม่ได้ทำตามคำสั่งเจ้าของ (หยุดไว้)

ไม่ได้ติด tag ไม่ได้ออก release ไม่ได้ rename repo ไม่ได้แก้ About/topics ไม่ได้สร้าง repo redirect และไม่ได้ push main
จึง**ยังไม่มี**ลิงก์ release, repo ใหม่, เว็บใหม่ หรือผล curl ของ redirect
คำสั่งทั้งหมดอยู่ใน `notes/releases/RENAME-RUNBOOK.md` เรียงตามลำดับ ขั้นที่ 6 คือคำสั่งตรวจผล (codesign, og:title, redirect)

## สิ่งที่ทำแล้ว

- **โค้ด:** ชื่อแอป หน้าต่าง Dock และไฟล์ติดตั้งเป็น Interceptly · ชื่อ MCP server คือ `interceptly` (serverInfo และทุก config ที่แอปสร้าง) · crate `interceptly` และ `interceptly-core` · Bundle ID `io.github.ittipong.interceptly` · ใบรับรอง `Interceptly Root CA` · โฟลเดอร์ข้อมูล `interceptly` · `.interceptly.yml` · ตัวแปร `INTERCEPTLY_*` · ข้อความ error, หน้าใบรับรองที่มือถือเปิดผ่าน QR, header `X-Interceptly` และ "Start when Interceptly opens" · version 0.3.0
- **ตัดงานรองรับผู้ใช้เดิมตามคำสั่งเจ้าของ:** ไม่ย้ายโฟลเดอร์เดิม ไม่โหลด CA เดิม ไม่มีปุ่มสร้างใบรับรองใหม่ ไม่อ่าน `.proxy.yml` และไม่อ่านตัวแปร `MOBILE_DEBUG_PROXY_*` (ที่เคยเขียนไปแล้วลบออกหมด)
  - ข้อนี้ขัดกับ spec เดิมที่บอกว่า "CA เดิมใช้ต่อได้" ผมทำตามคำสั่งล่าสุดของเจ้าของ release notes จึงบอกผู้ใช้เดิมให้ติดตั้งใบรับรองใหม่และลบใบเดิมออกจากมือถือ
- **ระบบแจ้งเวอร์ชันใหม่** (`crates/app/src/update.rs`):
  - เช็ก GitHub Releases ของ `Ittipong/interceptly-mcp` เบื้องหลัง ไม่เกินวันละครั้ง เก็บผลไว้ใน `update-check.json`
  - build ที่เป็น beta นับ pre-release ด้วย รุ่นปกตินับเฉพาะรุ่นปกติ เทียบด้วย semver
  - แถบแจ้ง "Interceptly X is available" มีปุ่ม Download (เปิดได้เฉพาะลิงก์ github.com) และ Not now (ไม่แจ้งเวอร์ชันนั้นซ้ำ)
  - สวิตช์ "Check for new versions" อยู่ที่แถบสถานะด้านล่าง เพราะแอปไม่มีหน้า Settings
  - `get_status` ของ MCP มี `app_version` และ `update` พร้อมลิงก์ดาวน์โหลด
  - ออฟไลน์หรือ GitHub ตอบ error จะไม่แสดงอะไร และส่งออกไปแค่ request นั้น ไม่มี telemetry
  - test 9 ตัวใช้ server จำลองแทน GitHub ครอบคลุม: เทียบ beta/รุ่นปกติ, ไม่แจ้งซ้ำหลังกดปิด, ปิดแล้วไม่ยิง request, ไม่เช็กซ้ำภายในวันเดียว, ออฟไลน์ หรือได้ 500 และ JSON เสีย
  - README และ FAQ ทั้ง 11 ภาษาเขียนไว้ว่าแอปเช็กเวอร์ชันกับ GitHub และปิดได้
- **เวอร์ชัน:** crate ยังเป็น 0.3.0 เพราะ .msi รับ pre-release ไม่ได้ (ทำแบบเดียวกับรุ่น 0.2) แต่ build จาก tag จะใช้เวอร์ชันของ tag คือ 0.3.0-beta.1 ทั้งในแอป, MCP และการเช็กเวอร์ชัน workflow ตรวจให้ด้วยว่า tag ตรงกับ crate
- **ไฟล์ติดตั้ง:** workflow เปลี่ยนชื่อทั้ง 6 ไฟล์เป็น `Interceptly_0.3.0-beta.1_<arch>.<ext>`
  - ต่างจากรุ่น 0.2 ที่ใช้ `_0.2.0_` ผมเลือกใส่ `-beta.1` ในชื่อไฟล์ เพื่อไม่ให้ beta แต่ละรุ่นชื่อซ้ำกัน
  - release notes อ่านจาก `notes/releases/<tag>.md`
- **เว็บ 11 ภาษา:**
  - เปลี่ยน title, description, og, บรรทัดเหนือหัวข้อ, หัวข้อ, ย่อหน้าใต้หัวข้อ, บรรทัดเล็ก และเพิ่มกล่องคำสั่ง
  - เรียงแหล่ง traffic เป็น web, backend, mobile, terminal ทุกจุด (การ์ดแหล่ง, loop, README, diagram, คำแนะนำของ MCP)
  - og:title ทุกภาษาไม่เกิน 60 ตัวอักษร (ยาวสุดคือ fr/es 58) และ `<title>` ไม่เกิน 57
  - หัวข้อไทยคือ "AI agent ตรวจและแก้ API traffic ให้ผ่าน MCP ไม่ต้องคลิกสักครั้ง" และ og ไทยคือ "AI ตรวจและแก้ API ให้ ไม่ต้องคลิกเลย"
  - URL ใหม่อยู่ใน canonical, hreflang, JSON-LD, sitemap และ robots
- **README:** ทำตามภาพจำลองในหน้าสรุป มี Quick start และส่วน "Interceptly vs Proxyman"
- **ตาราง vs Proxyman:** ใส่เฉพาะสิ่งที่อ่านได้จาก docs.proxyman.com/mcp และ proxyman.com/pricing ทุกแถวมีลิงก์ที่มา
  - แถว "ตาม request ข้ามเซอร์วิส" ตัดออก เพราะหาใน docs ไม่เจอ
  - แถว "agent ตั้งค่าแหล่ง traffic เอง" ใส่ ✅ ให้ Proxyman ด้วย เพราะ docs มี `inject_terminal` และ `run_guided_setup`
  - เพิ่มแถว "ซ่อน secret จาก AI" ซึ่งมีทั้งคู่
  - ราคาของ Proxyman: free to start, license แบบซื้อขาดเริ่ม $89 ต่อ seat
  - ไม่ได้เขียนว่า Proxyman "ไม่ใช่ open source" เพราะไม่มีหน้าไหนของเขาเขียนไว้ตรงๆ
- **รูป:**
  - re-render og-image ด้วยหัวข้อ preview, social preview, screenshot (แสดงเวอร์ชันและสวิตช์เช็กเวอร์ชันใหม่), demo GIF/MP4/poster และ `docs/mcp-flow.svg` ทั้งหมดจากแอปที่เปลี่ยนชื่อแล้ว
  - ไอคอนเป็นแค่ `{ }` ไม่มีชื่อเดิม จึงไม่ต้องแก้
  - demo ยังเป็น session จริงเรื่อง order B-2 ไม่ใช่ "/checkout → 500" ตามภาพจำลอง เพราะการแต่งคลิปที่ไม่ได้อัดจริงจะไม่ตรงความจริง ถ้าต้องการแบบภาพจำลองต้องอัด session ใหม่
- **redirect เว็บเดิม:**
  - `python3 site/redirect.py` สร้างหน้า redirect ทุกภาษาไว้ที่ `site/redirect/` ใช้ meta refresh, canonical และ JS ที่เก็บ #section ไว้ พร้อม 404.html ที่ส่งไฟล์อื่น เช่น demo.mp4 ไปที่ path เดียวกันบนเว็บใหม่
  - ทดสอบกับ server ในเครื่องแล้ว
  - **เปลี่ยนจาก spec:** แนะนำให้วางหน้าเหล่านี้ใน repo `Ittipong/ittipong.github.io` แทนการสร้าง repo ชื่อ `mobile-debug-proxy` เพราะ GitHub docs เขียนว่า "If you create a new repository under your account in the future, do not reuse the original name of the renamed repository. If you do, redirects to the renamed repository will no longer work."
  - ผลข้างเคียงคือหน้าแรกของ ittipong.github.io จะกลายเป็นหน้า "ย้ายไป Interceptly"

## ผลทดสอบ

- `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -D warnings`, `cargo test --workspace --locked`: ผ่าน บน macOS (138 test, 1 ignored ตามเดิม)
  - **Windows และ Linux ยังไม่ได้ build** เพราะ CI รันเฉพาะ PR และ main ขั้นที่ 0 ของ runbook จึงให้รัน workflow Installers บน branch ก่อน
- **แอปจริง:** build แบบ release แล้วแพ็กเป็น .dmg ด้วยขั้นตอนเดียวกับ workflow (ad-hoc sign แล้วสร้าง .dmg ใหม่)
  - `codesign --verify --deep --strict` กับ `Interceptly.app` ใน .dmg ที่ mount แล้ว: valid on disk, satisfies its Designated Requirement
  - CFBundleName `Interceptly`, bundle ID `io.github.ittipong.interceptly`, ชื่อหน้าต่าง `Interceptly`
  - ใบรับรองที่สร้างได้: `CN=Interceptly Root CA, O=Interceptly`
  - หน้าใบรับรองตอบ "Interceptly root certificate"
- **MCP:** ทดสอบกับ Claude Code จริงผ่าน `claude -p --mcp-config <scratch> --strict-mcp-config` ชื่อ server `interceptly` (ไม่ได้แตะ config ของเจ้าของ)
  - เห็น 34 tool และ `add_mock` สำเร็จ
  - curl ผ่าน proxy ได้ 500 พร้อม `X-Interceptly: map-local`
  - เจอว่า `add_mock` ไม่ระบุ method จึงแก้กล่องคำสั่งบนเว็บไม่ให้เขียน "POST"
- **แถบแจ้งเวอร์ชันในแอปจริง:** แสดง "Interceptly 0.3.0-beta.2 is available" ได้ กด Not now แล้วบันทึกว่าปิด เปิดแอปใหม่แล้วไม่แสดงซ้ำ ติ๊กสวิตช์ออกแล้วบันทึก `enabled: false`
- **การย้ายข้อมูลและ CA เดิม:** ไม่ได้ทดสอบ เพราะเจ้าของสั่งตัดงานนี้ออกแล้ว

## ชื่อเดิมที่ยังเหลือ (`git grep -niE "mobile.?debug.?proxy|mobile_debug_proxy|MDP"`)

- `notes/any-source/*`: ประวัติ decision และ session ทดสอบของรุ่น 0.2 คงไว้ตามที่เป็นจริง
- `notes/releases/*`: release notes, runbook และรายงานนี้ ซึ่งอ้างชื่อเดิมโดยตั้งใจ (คำสั่ง `claude mcp remove mobile-debug-proxy` และ URL เดิม)
- `site/redirect.py` และ `site/redirect/*`: หน้า redirect จาก URL เดิม
- `assets/icon.icns`: เป็นไบต์ "Mdp" ที่บังเอิญอยู่ในข้อมูลรูปที่บีบอัดไว้ ไม่ใช่ข้อความ

## ไฟล์ที่เจ้าของต้องอัปโหลดเอง

`assets/social-preview.png` (1280×640) อัปโหลดที่ Settings › General › Social preview ของ repo

## สิ่งที่เจ้าของต้องทำเองต่อ

1. ตัดสินใจเรื่องที่ตั้งหน้า redirect: repo `ittipong.github.io` (แนะนำ) หรือ repo ชื่อเดิมตาม spec ซึ่งจะทำให้ GitHub เลิก redirect repo เดิม
2. สั่งรัน `notes/releases/RENAME-RUNBOOK.md` ตามลำดับ: ขั้น 0 build ทดสอบ 3 OS, rename repo, About/topics, push main แบบ fast-forward, redirect, tag และตรวจผล
3. อัปโหลด social preview · แก้ชื่อใน Buy Me a Coffee · จด interceptly.dev และบัญชี @interceptly ถ้าต้องการ · ตรวจเครื่องหมายการค้า
4. ใน Claude Code ของตัวเอง: `claude mcp remove mobile-debug-proxy` แล้ว `claude mcp add --transport http interceptly http://127.0.0.1:8900/mcp`
5. MCP Registry: repo ยังไม่มี `server.json` จึงยังไม่มีอะไรให้เปลี่ยน ถ้าจะลงทะเบียน ให้ใช้ชื่อ `io.github.ittipong/interceptly-mcp`
