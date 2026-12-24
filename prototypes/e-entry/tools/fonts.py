# 依各頁實際用到的字，向 Google Fonts 取子集字型（SIL OFL 1.1）。文字改過就重跑：python3 tools/fonts.py
import pathlib, re, urllib.parse, urllib.request
root = pathlib.Path(__file__).resolve().parent.parent
text = ''.join(p.read_text('utf8') for pat in ('*.html', '*/*.html', '*/*.js') for p in root.glob(pat))
han = ''.join(sorted(set(c for c in text if ord(c) > 0x2000) | set(map(chr, range(32, 127)))))
latin = ''.join(map(chr, range(32, 127))) + 'ÁÉÍÓÚÑáéíóúñæœ·—’“”'
UA = {'User-Agent': 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0 Safari/537.36'}
def get(url): return urllib.request.urlopen(urllib.request.Request(url, headers=UA), timeout=40).read()
for family, chars, name in (('Noto+Serif+TC:wght@200..900', han, 'noto-serif-tc-entry'), ('IM+Fell+English', latin, 'im-fell-english-entry')):
    css = get(f'https://fonts.googleapis.com/css2?family={family}&text={urllib.parse.quote(chars)}').decode()
    urls = re.findall(r'url\((https://[^)]+)\)', css)
    assert len(urls) == 1, css[:400]
    data = get(urls[0]); (root / 'fonts' / f'{name}.woff2').write_bytes(data)
    print(name, len(chars), 'chars', len(data) // 1024, 'KB')
