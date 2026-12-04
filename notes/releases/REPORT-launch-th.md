# รายงานการออก Interceptly v0.3.0-beta.1 (4 ธ.ค. 2026)

ทำครบตาม `notes/releases/RENAME-RUNBOOK.md` ทุกขั้น ไม่มีการ force push และไม่ได้ลบ release หรือ tag เก่า (v0.1.0-beta.1–3 และ v0.2.0-beta.1 ยังอยู่ครบ)

## ลิงก์

- Release: https://github.com/Ittipong/interceptly-mcp/releases/tag/v0.3.0-beta.1 (Pre-release ชื่อ "Interceptly v0.3.0-beta.1" ใช้ release notes ที่เตรียมไว้)
- Repo ใหม่: https://github.com/Ittipong/interceptly-mcp
- เว็บใหม่: https://ittipong.github.io/interceptly-mcp/
- Repo สำหรับ redirect: https://github.com/Ittipong/ittipong.github.io (มีแค่ `404.html`, `.nojekyll` และโฟลเดอร์ `mobile-debug-proxy/`)

## ลำดับที่ทำ

1. **ขั้น 0:** รัน workflow Installers บน branch ([run 47283301411](https://github.com/Ittipong/interceptly-mcp/actions/runs/47283301411))
   - Windows, macOS และ Linux ผ่านในรอบแรก ไม่ต้องแก้อะไร
   - ได้ไฟล์ครบ 6 ไฟล์ชื่อ `Interceptly_0.3.0_*`
2. **redirect:** สร้าง repo `Ittipong/ittipong.github.io` แล้ววางหน้าจาก `site/redirect/`
   - Pages เปิดเองจาก main
   - ทำก่อน rename เพื่อให้ URL เดิมเปลี่ยนเป็นหน้า redirect ทันทีที่ rename เสร็จ ไม่มีช่วงที่ลิงก์เสีย
3. **rename repo:** เปลี่ยนเป็น `interceptly-mcp` แล้วแก้ `origin` เป็น https://github.com/Ittipong/interceptly-mcp.git
   - `.git/config` ใช้ร่วมกันทุก worktree ของ proxy-app ทุก worktree จึงชี้ไป repo ใหม่ด้วย
4. **About, homepage, topics:** ตั้งตามหน้าสรุป ครบ 10 topic
5. **push main แบบ fast-forward:** `75be6e4..1ab0440` (ตรวจก่อนว่าเป็น fast-forward)
   - CI บน main ([run 47284837662](https://github.com/Ittipong/interceptly-mcp/actions/runs/47284837662)) ผ่านทั้ง macOS, Windows และ Linux (fmt, clippy, test)
   - Pages deploy สำเร็จ
6. **tag `v0.3.0-beta.1`** ที่ `1ab0440`
   - workflow Installers ([run 47285998520](https://github.com/Ittipong/interceptly-mcp/actions/runs/47285998520)) ผ่านทุก job
   - สร้าง pre-release ให้อัตโนมัติ

## ผลตรวจ

**ไฟล์ใน release (ครบ 6 ไฟล์ ชื่อถูก)**

- `Interceptly_0.3.0-beta.1_aarch64.dmg`
- `Interceptly_0.3.0-beta.1_x64.dmg`
- `Interceptly_0.3.0-beta.1_x64-setup.exe`
- `Interceptly_0.3.0-beta.1_x64_en-US.msi`
- `Interceptly_0.3.0-beta.1_amd64.deb`
- `Interceptly_0.3.0-beta.1_x86_64.AppImage`

**codesign:** `codesign --verify --deep --strict` กับ `Interceptly.app` ใน .dmg ที่ดาวน์โหลดจาก release ได้ผล "valid on disk / satisfies its Designated Requirement"
- CFBundleName `Interceptly`, bundle ID `io.github.ittipong.interceptly`

**เว็บใหม่:**

```
<title>Interceptly: open-source Proxyman alternative with MCP</title>
<meta property="og:title" content="AI agent inspects &amp; manipulates API traffic. Zero clicks.">
/th/: <meta property="og:title" content="AI ตรวจและแก้ API ให้ ไม่ต้องคลิกเลย">
og-image.png, demo.mp4, demo.gif, sitemap.xml, robots.txt: 200
```

**redirect ของเว็บเดิม (curl):**

```
en      url=https://ittipong.github.io/interceptly-mcp/
th/     url=https://ittipong.github.io/interceptly-mcp/th/
zh-CN/  url=https://ittipong.github.io/interceptly-mcp/zh-CN/
ja/     url=https://ittipong.github.io/interceptly-mcp/ja/
ko/     url=https://ittipong.github.io/interceptly-mcp/ko/
es/     url=https://ittipong.github.io/interceptly-mcp/es/
pt-BR/  url=https://ittipong.github.io/interceptly-mcp/pt-BR/
de/     url=https://ittipong.github.io/interceptly-mcp/de/
fr/     url=https://ittipong.github.io/interceptly-mcp/fr/
vi/     url=https://ittipong.github.io/interceptly-mcp/vi/
id/     url=https://ittipong.github.io/interceptly-mcp/id/
https://ittipong.github.io/mobile-debug-proxy (ไม่มี /)  → 301 ไป .../mobile-debug-proxy/ แล้ว redirect ต่อ
https://ittipong.github.io/mobile-debug-proxy/demo.mp4   → หน้า 404 ที่มี JS ส่งต่อไป /interceptly-mcp/demo.mp4
```

**redirect ของ repo เดิม (curl):**

```
curl -sI https://github.com/Ittipong/mobile-debug-proxy
HTTP/2 301
location: https://github.com/Ittipong/interceptly-mcp
```

**แอปที่ติดตั้งจาก release:** copy `Interceptly.app` จาก .dmg ของ release แล้วเปิดด้วยโฟลเดอร์ข้อมูลทดสอบ
- ชื่อหน้าต่างคือ "Interceptly" และแถบสถานะแสดง "Interceptly 0.3.0-beta.1" กับสวิตช์ "Check for new versions" ที่เปิดอยู่
- **ระบบแจ้งเวอร์ชันทำงาน:** แอปเช็ก GitHub จริงและบันทึก `last_checked` ซึ่งจะบันทึกก็ต่อเมื่อ GitHub ตอบสำเร็จ ได้ผล `available: null` ถูกต้อง เพราะรุ่นนี้คือรุ่นล่าสุด ไม่มีแถบหรือ error แสดง
- MCP: serverInfo เป็น `interceptly` เวอร์ชัน `0.3.0-beta.1` และ `get_status` คืน `app_version: 0.3.0-beta.1` กับ `update: {available: null}`

## สิ่งที่แก้ระหว่างทาง

- โค้ดไม่ต้องแก้: CI บน branch และ main ผ่านทั้ง 3 ระบบในรอบแรก
- **runbook:** คำสั่ง push main ที่เขียนเป็น `"origin/$BRANCH:refs/heads/main"` ใช้ไม่ได้ใน zsh เพราะ zsh อ่าน `$BRANCH:r` เป็น modifier
  - ครั้งแรก git ปฏิเสธเพราะหา ref ไม่เจอ จึงไม่มีอะไรถูก push ผิด
  - แก้ใน runbook เป็น `${BRANCH}` แล้ว

## ชื่อเดิมที่ยังเหลือใน repo (ตั้งใจ)

- `notes/any-source/*`: ประวัติของรุ่น 0.2
- `notes/releases/*`: release notes, runbook และรายงาน ที่อ้างคำสั่ง `claude mcp remove mobile-debug-proxy` และ URL เดิม
- `site/redirect*`: หน้า redirect ที่ใช้งานอยู่
- `assets/icon.icns`: ไบต์ "Mdp" ในข้อมูลรูปที่บีบอัดไว้ ไม่ใช่ข้อความ

## สิ่งที่เจ้าของต้องทำเอง

1. อัปโหลด `assets/social-preview.png` (1280×640) ที่ https://github.com/Ittipong/interceptly-mcp/settings › Social preview
2. เปลี่ยนชื่อหน้า Buy Me a Coffee (ลิงก์ buymeacoffee.com/ittipongit7 ยังใช้ได้)
3. ใน Claude Code ของตัวเอง:
   ```bash
   claude mcp remove mobile-debug-proxy
   claude mcp add --transport http interceptly http://127.0.0.1:8900/mcp
   ```
4. ปิดและลบแอป Mobile Debug Proxy เดิม แล้วติดตั้ง Interceptly จาก release
   - ติดตั้งและ Trust ใบรับรอง **Interceptly Root CA** ใหม่บนมือถือและ simulator (Device setup)
   - ลบ Mobile Debug Proxy Root CA เดิมออก
5. ถ้าต้องการ: จด interceptly.dev, บัญชี @interceptly และตรวจเครื่องหมายการค้า
6. ถ้าต้องการลงทะเบียน MCP Registry ให้ใช้ชื่อ `io.github.ittipong/interceptly-mcp` (repo ยังไม่มี `server.json`)
7. หน้าแรกของ https://ittipong.github.io/ ตอนนี้แสดงหน้า "ย้ายไป Interceptly" ถ้าวันหน้าจะทำหน้า user site ให้แก้ repo `ittipong.github.io` โดยคงโฟลเดอร์ `mobile-debug-proxy/` ไว้
