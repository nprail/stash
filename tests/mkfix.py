"""Generate the fixture tree that tests/api_smoke.py expects. Usage: mkfix.py <dir>  (needs ffmpeg for the image/video/audio fixtures)."""
import os, zipfile, sys, subprocess, shutil
root = sys.argv[1]
def w(path, data, mode='w'):
    p = os.path.join(root, path); os.makedirs(os.path.dirname(p), exist_ok=True)
    with open(p, mode) as f: f.write(data)
def pdf(path, pages):
    """Minimal text PDF (Helvetica, one stream per page) so fixtures need no CUPS/Ghostscript."""
    p = os.path.join(root, path); os.makedirs(os.path.dirname(p), exist_ok=True)
    esc = lambda t: t.replace("\\", "\\\\").replace("(", "\\(").replace(")", "\\)")
    objs = []  # 1 catalog, 2 pages, 3 font, then (page, content) pairs
    kids = []
    for i, text in enumerate(pages):
        lines = text.split("\n")
        stream = "BT /F1 12 Tf 14 TL 72 720 Td " + " T* ".join(f"({esc(l)}) Tj" for l in lines) + " ET"
        page_id, cont_id = 4 + 2 * i, 5 + 2 * i
        kids.append(f"{page_id} 0 R")
        objs.append((page_id, f"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {cont_id} 0 R >>"))
        objs.append((cont_id, f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream"))
    allobjs = [(1, "<< /Type /Catalog /Pages 2 0 R >>"), (2, f"<< /Type /Pages /Kids [{' '.join(kids)}] /Count {len(pages)} >>"),
               (3, "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>")] + objs
    out = b"%PDF-1.4\n"; offs = {}
    for oid, body in allobjs:
        offs[oid] = len(out); out += f"{oid} 0 obj\n{body}\nendobj\n".encode("latin-1")
    xref = len(out); n = len(allobjs) + 1
    out += f"xref\n0 {n}\n0000000000 65535 f \n".encode() + b"".join(f"{offs[i]:010d} 00000 n \n".encode() for i in range(1, n))
    out += f"trailer\n<< /Size {n} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n".encode()
    open(p, "wb").write(out)
def docx(path, paras):
    body = "".join(f"<w:p><w:r><w:t>{p}</w:t></w:r></w:p>" for p in paras)
    p = os.path.join(root, path); os.makedirs(os.path.dirname(p), exist_ok=True)
    with zipfile.ZipFile(p, 'w') as z:
        z.writestr('[Content_Types].xml', '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>')
        z.writestr('word/document.xml', f'<?xml version="1.0"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}</w:body></w:document>')
def xlsx(path, rows, sheet="Quotes"):
    ss = []; cells = ""
    for r, row in enumerate(rows, 1):
        cs = ""
        for c, v in enumerate(row):
            ref = "ABCDEF"[c]+str(r)
            if isinstance(v, str):
                ss.append(v); cs += f'<c r="{ref}" t="s"><v>{len(ss)-1}</v></c>'
            else: cs += f'<c r="{ref}"><v>{v}</v></c>'
        cells += f'<row r="{r}">{cs}</row>'
    p = os.path.join(root, path); os.makedirs(os.path.dirname(p), exist_ok=True)
    with zipfile.ZipFile(p, 'w') as z:
        z.writestr('[Content_Types].xml', '<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>')
        z.writestr('xl/workbook.xml', f'<workbook><sheets><sheet name="{sheet}" sheetId="1" r:id="rId1"/></sheets></workbook>')
        z.writestr('xl/sharedStrings.xml', "<sst>" + "".join(f"<si><t>{s}</t></si>" for s in ss) + "</sst>")
        z.writestr('xl/worksheets/sheet1.xml', f'<worksheet><sheetData>{cells}</sheetData></worksheet>')
pdf("Contracts/Hartley-roof-quote.pdf", ["Hartley Roofing - Quote\nTotal for tear-off, underlayment and 25-year architectural shingles: $14,200.\nQuote valid through March 31.", "Terms: 50% deposit. Warranty: 25 years on shingles."])
pdf("Contracts/Summit-roofing-estimate.pdf", ["Summit Roofing - Estimate\nEstimate for full roof replacement: $16,850. Includes permit."])
pdf("Contracts/Ridgeline-roofing-bid.pdf", ["Ridgeline Roofing\nBid for roof replacement and gutters: $18,400."])
pdf("Taxes/2025-Return.pdf", ["Form 1040 - 2025 Return\nAdjusted gross income and total tax summary for the year."])
pdf("Taxes/W2-eventOne.pdf", ["W-2 Wage and Tax Statement\nEmployer: eventOne"])
xlsx("Home/Roof-estimates-compare.xlsx", [["Contractor","Quote"],["Hartley",14200],["Summit",16850],["Ridgeline",18400],["Lowest","Hartley"]])
xlsx("Home/budget-2026.xlsx", [["Category","Amount"],["Mortgage",2100],["Groceries",800]], "Budget")
docx("Home/Inspection-notes.docx", ["Home inspection findings", "The roof shingles show moderate wear near the chimney.", "Recommend replacing the water heater within two years."])
w("Home/notes.md", "# Home notes\n\n- Call Hartley back about gutters before signing.\n- Ask if the roof quote covers drip edge.\n- Kitchen reno: choose quartz countertops.\n\n```js\nconsole.log('hello stash')\n```\n")
w("Home/todo.txt", "buy paint\nschedule gutter cleaning\nrenew passport\n")
w("Home/data.csv", "date,item,amount\n2026-01-03,Coffee,4.50\n2026-01-04,Lumber,120.00\n")
w("Home/script.py", "def greet(name):\n    return f'hello {name}'\nprint(greet('stash'))\n")
w("Receipts/2026-11-28-hardware.txt", "Hardware store receipt: nails, screws, 2 gallons paint. Total $48.12\n")
w("Receipts/2026-11-20-grocery.txt", "Grocery receipt: apples, bread, milk. Total $37.80\n")
w("Private/secret-plan.md", "# Secret plan\nThis folder is excluded from AI with .stash-noai. The launch codes are swordfish.\n")
w("Private/.stash-noai", "")
w(".stashignore", "*.tmp\nignored-dir/\n")
w("ignored-dir/hidden.txt", "should be ignored")
w("scratch.tmp", "ignored")
w("Contracts/.DS_Store", "x")
os.makedirs(os.path.join(root,"Empty folder"), exist_ok=True)
for name, color in [("kitchen-reno.jpg","orange"),("Photos/beach.jpg","skyblue"),("Photos/sunset.jpg","tomato")]:
    p = os.path.join(root, name); os.makedirs(os.path.dirname(p), exist_ok=True)
    subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i",f"color=c={color}:s=1600x1000","-frames:v","1","-q:v","4",p])
subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","testsrc=duration=4:size=640x360:rate=24","-f","lavfi","-i","sine=frequency=440:duration=4","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-shortest",os.path.join(root,"Photos/clip.mp4")])
subprocess.run(["ffmpeg","-v","error","-y","-f","lavfi","-i","sine=frequency=330:duration=3",os.path.join(root,"Home/tone.mp3")])
with open(os.path.join(root,"backup-2025.zip"),"wb") as f: f.write(os.urandom(300000))
with zipfile.ZipFile(os.path.join(root,"archive.zip"),'w') as z: z.writestr("a.txt","hello")
# many files folder for virtualization
os.makedirs(os.path.join(root,"Bulk"), exist_ok=True)
for i in range(1500): open(os.path.join(root,"Bulk",f"file-{i:04d}.txt"),"w").write(f"bulk file {i}\n")
# OCR fixtures: a picture of text and a PDF that is only a picture (no text layer)
os.makedirs(os.path.join(root, "Scans"), exist_ok=True)
for f in ("receipt.png", "scan.pdf"):
    shutil.copy(os.path.join(os.path.dirname(os.path.abspath(__file__)), "fixtures", f), os.path.join(root, "Scans", f))
