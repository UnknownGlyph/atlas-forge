"""Atlas Forge introduction film: titles, captions, music, transitions.
compose.py <video dir> <out.mp4>   (shots in <video dir>/shots)"""
import os, subprocess, sys, wave
import numpy as np
from PIL import Image, ImageDraw, ImageFilter, ImageFont

D, OUT = sys.argv[1], sys.argv[2]
W, H, FPS = 1920, 1080, 30
FADE = 0.6
FONTS = 'C:/Windows/Fonts/'
bold = lambda s: ImageFont.truetype(FONTS + 'msyhbd.ttc', s)
plain = lambda s: ImageFont.truetype(FONTS + 'msyh.ttc', s)
light = lambda s: ImageFont.truetype(FONTS + 'msyhl.ttc', s)
WORK = os.path.join(D, 'work')
os.makedirs(WORK, exist_ok=True)
ACCENT = (230, 150, 70)

SHOTS = [
    ('01-create', '从一片海洋开始', '画出大陆与国家，按面积自动划分省份，设立城市'),
    ('02-zoom', '层次分明的缩放', '国、省、地区与城镇各在自己的尺度出现，边界与名称平滑过渡'),
    ('03-fly', '跨越大洲', '一键飞往任一国家：八百多个行政单位、七百多座城市依旧流畅'),
    ('04-theme', '专题地图', '人口、面积或任何数据字段，一键分级设色'),
    ('05-years', '随年份变化的疆域', '每一次边界变动都记在时间轴上，可逐年回看'),
    ('06-globe', '平面与球体', '同一份地图，随时转到球面上查看'),
    ('07-stars', '行星与星空', '为世界设定恒星系、轨道，推算日食与月食'),
]


def run(args):
    subprocess.check_call(['ffmpeg', '-loglevel', 'error', '-y'] + args)


def duration(f):
    return float(subprocess.check_output(['ffprobe', '-v', 'error', '-show_entries', 'format=duration', '-of', 'csv=p=0', f]).decode())


def frame_of(f, t):
    png = os.path.join(WORK, 'grab.png')
    run(['-ss', str(t), '-i', f, '-frames:v', '1', png])
    return Image.open(png).convert('RGB')


def text_w(draw, s, font, spacing=0):
    return draw.textlength(s, font=font) + spacing * (len(s) - 1)


def spaced(draw, xy, s, font, fill, spacing=0):
    x, y = xy
    for ch in s:
        draw.text((x, y), ch, font=font, fill=fill)
        x += draw.textlength(ch, font=font) + spacing


def caption(i, title, line):
    """A panel at the top left of the map: chapter number, title, line."""
    img = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    t, s, n = bold(46), plain(25), bold(20)
    w = max(text_w(d, title, t, 3), text_w(d, line, s)) + 76
    x, y = 84, 108
    shadow = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([x + 4, y + 8, x + w + 4, y + 158], 16, fill=(0, 0, 0, 90))
    img = Image.alpha_composite(img, shadow.filter(ImageFilter.GaussianBlur(10)))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([x, y, x + w, y + 150], 16, fill=(22, 26, 34, 222))
    d.rounded_rectangle([x, y, x + 7, y + 150], 3, fill=ACCENT + (255,))
    d.text((x + 34, y + 18), f'{i:02d}', font=n, fill=ACCENT + (255,))
    spaced(d, (x + 34, y + 42), title, t, (255, 255, 255, 255), 3)
    d.text((x + 34, y + 104), line, font=s, fill=(214, 222, 232, 255))
    path = os.path.join(WORK, f'cap{i}.png')
    img.save(path)
    return path


def card(name, secs, draw_text, background):
    """A title card: a dimmed, slowly drifting picture and text fading in."""
    base = background.resize((int(W * 1.08), int(H * 1.08)), Image.LANCZOS).filter(ImageFilter.GaussianBlur(7))
    shade = Image.new('RGB', base.size, (12, 16, 24))
    base = Image.blend(base, shade, 0.62)
    p = subprocess.Popen(['ffmpeg', '-loglevel', 'error', '-y', '-f', 'rawvideo', '-pix_fmt', 'rgb24', '-s', f'{W}x{H}', '-r', str(FPS), '-i', '-',
                          '-c:v', 'libx264', '-preset', 'slow', '-crf', '14', '-pix_fmt', 'yuv420p', os.path.join(WORK, f'{name}.mp4')], stdin=subprocess.PIPE)
    n = int(secs * FPS)
    for k in range(n):
        t = k / FPS
        dx = (base.width - W) * (0.2 + 0.6 * k / n)
        frame = base.crop((int(dx), int((base.height - H) / 2), int(dx) + W, int((base.height - H) / 2) + H))
        frame = frame.convert('RGBA')
        layer = Image.new('RGBA', (W, H), (0, 0, 0, 0))
        draw_text(ImageDraw.Draw(layer), t, secs)
        frame = Image.alpha_composite(frame, layer).convert('RGB')
        p.stdin.write(frame.tobytes())
    p.stdin.close()
    p.wait()
    return os.path.join(WORK, f'{name}.mp4')


def ramp(t, start, length=0.7):
    x = min(max((t - start) / length, 0.0), 1.0)
    return x * x * (3 - 2 * x)


def intro_text(d, t, secs):
    a = ramp(t, 0.35)
    rise = int(18 * (1 - a))
    title = 'Atlas Forge'
    f = bold(128)
    w = text_w(d, title, f, 4)
    spaced(d, ((W - w) / 2, 360 + rise), title, f, (255, 255, 255, int(255 * a)), 4)
    b = ramp(t, 1.0)
    d.rectangle([(W - 120) / 2, 540, (W + 120) / 2, 544], fill=ACCENT + (int(255 * b),))
    sub = '为架空世界与历史地图而生的桌面地图创作软件'
    f2 = plain(40)
    d.text(((W - text_w(d, sub, f2)) / 2, 578), sub, font=f2, fill=(226, 232, 240, int(255 * b)))
    c = ramp(t, 1.6)
    small = '原生 · 离线 · 开源（MIT）'
    f3 = light(28)
    d.text(((W - text_w(d, small, f3, 6)) / 2, 660), '', font=f3)
    spaced(d, ((W - text_w(d, small, f3, 6)) / 2, 660), small, f3, (190, 200, 214, int(255 * c)), 6)


FEATURES = [
    ('共享边界的矢量拓扑', '两国之间的边界只存一条，改一处两边同时更新'),
    ('逐年变化的历史', '时间轴、事件、局部视图与自定义历法'),
    ('生成与自动划分', '新世界向导、自动划分国家与省份、道路与名称'),
    ('图层、数据与专题图', '文化与宗教图层、数据字段，CSV / GeoJSON / Shapefile'),
    ('导出与版式', 'PNG、SVG、PDF，逐年系列与动画'),
    ('世界资料、气候与星图', '图文资料、逐月气候参考、恒星系与日月食'),
    ('脚本与 AI 接口', '离线脚本、插件、MCP 服务器与内置 AI 助手'),
]


def outro_text(d, t, secs):
    a = ramp(t, 0.2)
    f = bold(64)
    d.text((170, 150 - int(12 * (1 - a))), 'Atlas Forge', font=f, fill=(255, 255, 255, int(255 * a)))
    d.rectangle([172, 250, 262, 254], fill=ACCENT + (int(255 * a),))
    for i, (head, line) in enumerate(FEATURES):
        b = ramp(t, 0.6 + 0.22 * i, 0.5)
        y = 300 + i * 84 - int(10 * (1 - b))
        d.ellipse([174, y + 15, 186, y + 27], fill=ACCENT + (int(255 * b),))
        d.text((210, y), head, font=bold(32), fill=(255, 255, 255, int(255 * b)))
        d.text((210 + text_w(d, head, bold(32)) + 28, y + 6), line, font=plain(25), fill=(200, 210, 224, int(255 * b)))
    c = ramp(t, 2.6)
    d.text((170, 930), 'github.com/UnknownGlyph/atlas-forge', font=bold(34), fill=ACCENT + (int(255 * c),))
    d.text((170, 984), 'Windows 10 / 11 x64 便携版 · 0.2.5 Alpha · MIT 开源', font=plain(24), fill=(190, 200, 214, int(255 * c)))


# the shots with their captions
segments = []
for i, (name, title, line) in enumerate(SHOTS, 1):
    src = os.path.join(D, 'shots', f'{name}.mp4')
    dur = duration(src)
    cap = caption(i, title, line)
    out = os.path.join(WORK, f'seg{i}.mp4')
    run(['-i', src, '-loop', '1', '-t', f'{dur:.3f}', '-i', cap, '-filter_complex',
         f'[1]format=rgba,fade=in:st=0.35:d=0.5:alpha=1,fade=out:st={dur - 1.0:.2f}:d=0.5:alpha=1[c];[0][c]overlay=0:0,fps={FPS},format=yuv420p[v]',
         '-map', '[v]', '-c:v', 'libx264', '-preset', 'slow', '-crf', '15', out])
    segments.append((out, dur))

globe = frame_of(os.path.join(D, 'shots', '06-globe.mp4'), 8.8)
segments.insert(0, (card('intro', 4.6, intro_text, globe), 4.6))
world = frame_of(os.path.join(D, 'shots', '03-fly.mp4'), 4.0)
segments.append((card('outro', 7.5, outro_text, world), 7.5))

total = sum(d for _, d in segments) - FADE * (len(segments) - 1)
print('length', round(total, 2))

# music: a slow pad over four chords, bells at the changes
sr = 44100
n = int((total + 0.5) * sr)
tt = np.arange(n) / sr
hz = lambda m: 440.0 * 2 ** ((m - 69) / 12)
chords = [[53, 57, 60, 64, 69], [55, 59, 62, 67, 71], [52, 55, 59, 62, 67], [57, 60, 64, 67, 71]]
bar = 4.0
left = np.zeros(n)
right = np.zeros(n)
for k in range(int(total / bar) + 2):
    notes = chords[k % 4]
    start = k * bar
    env = np.clip((tt - start) / 1.6, 0, 1) * np.clip((start + bar + 1.6 - tt) / 1.6, 0, 1)
    env = env ** 1.5
    for j, m in enumerate(notes):
        f = hz(m - 12)
        amp = 0.11 / (1 + 0.3 * j)
        left += amp * env * (np.sin(2 * np.pi * f * 0.9985 * tt) + 0.25 * np.sin(2 * np.pi * 2 * f * tt))
        right += amp * env * (np.sin(2 * np.pi * f * 1.0015 * tt + 0.7) + 0.25 * np.sin(2 * np.pi * 2 * f * tt + 0.3))
    bass = hz(notes[0] - 24)
    left += 0.12 * env * np.sin(2 * np.pi * bass * tt)
    right += 0.12 * env * np.sin(2 * np.pi * bass * tt)
    for b, m in enumerate([notes[-1] + 12, notes[2] + 12]):
        at = start + 0.05 + b * 1.9
        e = np.where(tt >= at, np.exp(-(tt - at) * 2.2), 0.0)
        tone = np.sin(2 * np.pi * hz(m) * tt) + 0.3 * np.sin(2 * np.pi * hz(m) * 2.76 * tt) * np.exp(-(np.maximum(tt - at, 0)) * 6)
        left += 0.05 * e * tone
        right += 0.04 * e * tone
# a little room: two soft echoes
for delay, g in [(0.23, 0.3), (0.41, 0.18)]:
    s = int(delay * sr)
    left[s:] += g * right[:-s]
    right[s:] += g * left[:-s].copy()
fade = np.clip(tt / 2.0, 0, 1) * np.clip((total - tt) / 3.0, 0, 1)
mix = np.stack([left, right], 1) * fade[:, None]
mix = mix / np.abs(mix).max() * 0.35
wav = os.path.join(WORK, 'music.wav')
with wave.open(wav, 'wb') as w:
    w.setnchannels(2)
    w.setsampwidth(2)
    w.setframerate(sr)
    w.writeframes((mix * 32767).astype(np.int16).tobytes())

# all of it, cross-faded
args = []
for f, _ in segments:
    args += ['-i', f]
args += ['-i', wav]
parts = []
for i in range(len(segments)):
    parts.append(f'[{i}]fps={FPS},settb=AVTB,format=yuv420p[s{i}]')
prev, offset = 's0', 0.0
for i in range(1, len(segments)):
    offset += segments[i - 1][1] - FADE
    out = f'x{i}'
    parts.append(f'[{prev}][s{i}]xfade=transition=fade:duration={FADE}:offset={offset:.3f}[{out}]')
    prev = out
run(args + ['-filter_complex', ';'.join(parts), '-map', f'[{prev}]', '-map', f'{len(segments)}:a',
            '-c:v', 'libx264', '-preset', 'slow', '-crf', '17', '-pix_fmt', 'yuv420p', '-c:a', 'aac', '-b:a', '160k', '-shortest', '-movflags', '+faststart', OUT])
print('wrote', OUT)
