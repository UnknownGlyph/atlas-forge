"""Atlas Forge introduction film: titles, section cards, captions, timed
subtitles, music and transitions.
tour_video.py <video dir> <out.mp4>
The shots and their explanations are in <video dir>/shots (NAME.mp4 and
NAME.json, as `interface_tour` writes them); work files go to <video dir>/work."""
import json, os, subprocess, sys, wave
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
# the middle of the map in the interface (the panels are on the right)
MAP_X = 760

# (section number, title, line) before the shot that opens it
SECTIONS = {
    '01-wizard': ('一', '从零创作一个世界', '向导生成 · 手绘陆地 · 切分国土 · 自动分省 · 河流与城市 · 历史'),
    '06-zoom': ('二', '驾驭大型工程', '一颗行星、三个大洲：八百多个行政单位，七百多座城市'),
    '10-earth': ('三', '真实地理数据', '导入 Natural Earth 公开数据：拓扑修复 · 投影 · 专题图'),
    '11-campaign': ('四', '模拟历史战役', '1812 年拿破仑远征俄国 · 博罗季诺会战'),
}
SHOTS = [
    ('01-wizard', '新世界向导', '设定参数，一次生成大陆、国家、河流与首都'),
    ('02-draw', '画陆地与领土', '手绘一座新岛，再用领土画笔把它划入邻国'),
    ('03-borders', '切分与自动划分', '手动切开国土、建立新国，再按面积自动分省'),
    ('04-rivers', '河流与城市', '单击画河、双击结束；放下城市，自动归入所在的省'),
    ('05-history', '逐年的历史', '修改只记在它的年份，之前的年份保持原样'),
    ('06-zoom', '层次分明的缩放', '国、省、地区与城镇各在自己的尺度出现'),
    ('07-fly', '跨越大洲', '选中国家，一键平滑飞往'),
    ('08-theme', '专题地图', '任何数据字段，分级设色并生成图例'),
    ('09-globe', '平面与球体', '同一份地图，随时转到球面上查看'),
    ('10-earth', '导入公开地理数据', '国界、河流与首都；四种投影；人口专题图'),
    ('11-campaign', '战略：进军莫斯科', '箭头宽度表示兵力，按时间推进'),
    ('12-borodino', '战术：博罗季诺会战', '河流、道路、工事、阵线与三路进攻'),
    ('13-retreat', '战略：冬季撤退', '黑色箭头为撤退兵力，标出沿途战斗'),
    ('14-stars', '行星与星空', '为世界设定恒星系、轨道，推算日食与月食'),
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


def soft_panel(box, radius, fill):
    """A rounded panel with a soft shadow, on a transparent picture."""
    img = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    x0, y0, x1, y1 = box
    shadow = Image.new('RGBA', (W, H), (0, 0, 0, 0))
    ImageDraw.Draw(shadow).rounded_rectangle([x0 + 4, y0 + 8, x1 + 4, y1 + 8], radius, fill=(0, 0, 0, 90))
    img = Image.alpha_composite(img, shadow.filter(ImageFilter.GaussianBlur(10)))
    ImageDraw.Draw(img).rounded_rectangle(box, radius, fill=fill)
    return img


def caption(i, title, line):
    """A panel at the top left of the map: shot number, title, line."""
    d = ImageDraw.Draw(Image.new('RGBA', (W, H)))
    t, s, n = bold(40), plain(23), bold(19)
    w = max(text_w(d, title, t, 3), text_w(d, line, s)) + 72
    x, y = 84, 100
    img = soft_panel([x, y, x + w, y + 136], 16, (22, 26, 34, 222))
    d = ImageDraw.Draw(img)
    d.rounded_rectangle([x, y, x + 7, y + 136], 3, fill=ACCENT + (255,))
    d.text((x + 32, y + 16), f'{i:02d}', font=n, fill=ACCENT + (255,))
    spaced(d, (x + 32, y + 38), title, t, (255, 255, 255, 255), 3)
    d.text((x + 32, y + 94), line, font=s, fill=(214, 222, 232, 255))
    path = os.path.join(WORK, f'cap{i}.png')
    img.save(path)
    return path


def subtitle(key, lines):
    """One or two lines of explanation at the bottom of the map."""
    d = ImageDraw.Draw(Image.new('RGBA', (W, H)))
    f = plain(31)
    w = max(text_w(d, l, f) for l in lines) + 64
    h = 30 + 46 * len(lines)
    x0, y1 = MAP_X - w / 2, H - 132
    img = soft_panel([x0, y1 - h, x0 + w, y1], 14, (14, 18, 26, 210))
    d = ImageDraw.Draw(img)
    for k, l in enumerate(lines):
        d.text((MAP_X - text_w(d, l, f) / 2, y1 - h + 14 + 46 * k), l, font=f, fill=(250, 250, 252, 255))
    path = os.path.join(WORK, f'sub-{key}.png')
    img.save(path)
    return path


def notes_of(name, dur):
    """The shot's explanations as (start, end, lines); notes given at the same
    moment are shown together."""
    try:
        notes = json.load(open(os.path.join(D, 'shots', f'{name}.json'), encoding='utf-8'))
    except FileNotFoundError:
        return []
    groups = []
    for n in notes:
        if groups and n['t'] - groups[-1][0] < 0.2:
            groups[-1][1].append(n['text'])
        else:
            groups.append((n['t'], [n['text']]))
    out = []
    for k, (t, lines) in enumerate(groups):
        end = groups[k + 1][0] if k + 1 < len(groups) else dur - 0.5
        out.append((max(t, 0.15), end, lines))
    return out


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
    spaced(d, ((W - text_w(d, small, f3, 6)) / 2, 660), small, f3, (190, 200, 214, int(255 * c)), 6)


def section_text(number, title, line):
    def draw(d, t, secs):
        a = ramp(t, 0.25)
        f = bold(30)
        label = f'第{number}部分'
        spaced(d, ((W - text_w(d, label, f, 8)) / 2, 380), label, f, ACCENT + (int(255 * a),), 8)
        b = ramp(t, 0.55)
        f2 = bold(84)
        spaced(d, ((W - text_w(d, title, f2, 6)) / 2, 432 + int(14 * (1 - b))), title, f2, (255, 255, 255, int(255 * b)), 6)
        c = ramp(t, 1.0)
        d.rectangle([(W - 100) / 2, 566, (W + 100) / 2, 570], fill=ACCENT + (int(255 * c),))
        f3 = plain(30)
        d.text(((W - text_w(d, line, f3)) / 2, 598), line, font=f3, fill=(214, 222, 232, int(255 * c)))
    return draw


FEATURES = [
    ('共享边界的矢量拓扑', '两国之间的边界只存一条，改一处两边同时更新'),
    ('逐年变化的历史', '时间轴、事件、局部视图与自定义历法'),
    ('生成与自动划分', '新世界向导、自动划分国家与省份、道路与名称'),
    ('图层、数据与专题图', '文化与宗教图层、数据字段，CSV / GeoJSON / Shapefile'),
    ('战役与线路', '宽箭头、锯齿阵线、工事与战斗符号，逐年事件'),
    ('导出与版式', 'PNG、SVG、PDF，逐年系列与动画'),
    ('世界资料、气候与星图', '图文资料、逐月气候参考、恒星系与日月食'),
    ('脚本与 AI 接口', '离线脚本、插件、MCP 服务器与内置 AI 助手'),
]


def outro_text(d, t, secs):
    a = ramp(t, 0.2)
    f = bold(64)
    d.text((170, 120 - int(12 * (1 - a))), 'Atlas Forge', font=f, fill=(255, 255, 255, int(255 * a)))
    d.rectangle([172, 220, 262, 224], fill=ACCENT + (int(255 * a),))
    for i, (head, line) in enumerate(FEATURES):
        b = ramp(t, 0.6 + 0.2 * i, 0.5)
        y = 262 + i * 76 - int(10 * (1 - b))
        d.ellipse([174, y + 15, 186, y + 27], fill=ACCENT + (int(255 * b),))
        d.text((210, y), head, font=bold(30), fill=(255, 255, 255, int(255 * b)))
        d.text((210 + text_w(d, head, bold(30)) + 28, y + 5), line, font=plain(24), fill=(200, 210, 224, int(255 * b)))
    c = ramp(t, 2.6)
    d.text((170, 900), 'github.com/UnknownGlyph/atlas-forge', font=bold(34), fill=ACCENT + (int(255 * c),))
    d.text((170, 952), 'Windows 10 / 11 x64 便携版 · 0.2.5 Alpha · MIT 开源', font=plain(24), fill=(190, 200, 214, int(255 * c)))
    d.text((170, 994), '片中数据：Natural Earth（公有领域）；1815 年疆域来自 historical-basemaps（GPL-3.0）；战役线路为示意', font=light(21), fill=(170, 180, 196, int(255 * c)))


# the shots with their captions and subtitles, and a card before each section
segments = []
for i, (name, title, line) in enumerate(SHOTS, 1):
    src = os.path.join(D, 'shots', f'{name}.mp4')
    if not os.path.exists(src):
        print('missing', name)
        continue
    dur = duration(src)
    if name in SECTIONS:
        number, head, text = SECTIONS[name]
        segments.append((card(f'section-{name}', 3.2, section_text(number, head, text), frame_of(src, min(dur * 0.6, dur - 0.5))), 3.2))
    inputs = ['-i', src, '-loop', '1', '-t', f'{dur:.3f}', '-i', caption(i, title, line)]
    graph = [f'[1]format=rgba,fade=in:st=0.35:d=0.5:alpha=1,fade=out:st={dur - 1.0:.2f}:d=0.5:alpha=1[c]', '[0][c]overlay=0:0[v0]']
    last = 'v0'
    for k, (start, end, lines) in enumerate(notes_of(name, dur)):
        inputs += ['-loop', '1', '-t', f'{dur:.3f}', '-i', subtitle(f'{name}-{k}', lines)]
        fade_out = max(end - 0.25, start + 0.3)
        graph.append(f'[{k + 2}]format=rgba,fade=in:st={start:.2f}:d=0.25:alpha=1,fade=out:st={fade_out:.2f}:d=0.25:alpha=1[s{k}]')
        graph.append(f'[{last}][s{k}]overlay=0:0[v{k + 1}]')
        last = f'v{k + 1}'
    graph.append(f'[{last}]fps={FPS},format=yuv420p[v]')
    out = os.path.join(WORK, f'seg{i}.mp4')
    run(inputs + ['-filter_complex', ';'.join(graph), '-map', '[v]', '-c:v', 'libx264', '-preset', 'slow', '-crf', '15', out])
    segments.append((out, dur))

globe = frame_of(os.path.join(D, 'shots', '09-globe.mp4'), 6.0)
segments.insert(0, (card('intro', 4.6, intro_text, globe), 4.6))
world = frame_of(os.path.join(D, 'shots', '10-earth.mp4'), 6.0)
segments.append((card('outro', 8.5, outro_text, world), 8.5))

total = sum(d for _, d in segments) - FADE * (len(segments) - 1)
print('length', round(total, 2))

# music: a slow pad, two progressions taking turns, bells at the changes
sr = 44100
n = int((total + 0.5) * sr)
tt = np.arange(n) / sr
hz = lambda m: 440.0 * 2 ** ((m - 69) / 12)
progressions = [
    [[53, 57, 60, 64, 69], [55, 59, 62, 67, 71], [52, 55, 59, 62, 67], [57, 60, 64, 67, 71]],
    [[50, 57, 60, 65, 69], [55, 59, 62, 65, 71], [48, 55, 60, 64, 67], [53, 57, 60, 64, 67]],
]
bar = 4.0
left = np.zeros(n)
right = np.zeros(n)
for k in range(int(total / bar) + 2):
    notes = progressions[(k // 8) % 2][k % 4]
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
