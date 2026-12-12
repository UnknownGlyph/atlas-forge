"""Atlas Forge 插件示例：给没有首都的国家设首都。

协议（每行一个 JSON，UTF-8）：
1. 启动后先从标准输入读到一行问候：protocol、atlas、plugin、command、params、permissions、world。
2. 之后每向标准输出写一个请求 {"id": …, "op": …, "args": {…}}，就从标准输入读回一行回答
   {"id": …, "ok": true, "result": …} 或 {"ok": false, "error": {"kind": …, "message": …}}。
3. plugin.log、plugin.progress 不需要回答；最后写 plugin.done 结束。
所有修改都在草稿上进行，用户看过结果再决定是否应用。只用 Python 标准库。
"""
import json
import sys

sys.stdin.reconfigure(encoding="utf-8")
sys.stdout.reconfigure(encoding="utf-8", newline="\n")

_next = 0


def call(op, **args):
    """发一个请求，等它的回答；失败时抛出异常。"""
    global _next
    _next += 1
    sys.stdout.write(json.dumps({"id": _next, "op": op, "args": args}, ensure_ascii=False) + "\n")
    sys.stdout.flush()
    reply = json.loads(sys.stdin.readline())
    if not reply.get("ok"):
        raise RuntimeError(f"{op}：{reply.get('error', {}).get('message')}")
    return reply["result"]


def tell(op, **args):
    """发一条不需要回答的消息。"""
    sys.stdout.write(json.dumps({"op": op, "args": args}, ensure_ascii=False) + "\n")
    sys.stdout.flush()


SUFFIXES = ("共和国", "王国", "联邦", "联盟", "公国", "群岛", "帝国", "国", "邦")


def capital_name(country, suffix):
    base = country
    for s in SUFFIXES:
        if base.endswith(s) and len(base) > len(s):
            base = base[: -len(s)]
            break
    return base + suffix


def inside(country_id):
    """境内的一点（entity.outline 给出一个必在其内的点）。"""
    outline = call("entity.outline", id=country_id, max_points=8)
    return outline.get("inside_point")


def main():
    hello = json.loads(sys.stdin.readline())
    params = hello.get("params", {})
    create = params.get("create_cities", True)
    suffix = params.get("suffix", "京")
    countries = call("entities.list", kind="country")["items"]
    cities = call("entities.list", kind="city")["items"]
    done = made = 0
    for i, country in enumerate(countries):
        tell("plugin.progress", message=country["name"], fraction=i / max(1, len(countries)))
        info = call("entity.get", id=country["id"])["in_context_year"]
        if info.get("capital"):
            continue
        own = [c for c in cities if (c.get("parent") or {}).get("id") == country["id"]]
        if own:
            call("edit.set_capital", entity=country["id"], city=own[0]["id"])
            tell("plugin.log", message=f"{country['name']}：以 {own[0]['name']} 为首都")
            done += 1
        elif create:
            at = inside(country["id"])
            if at is None:
                tell("plugin.log", message=f"{country['name']}：找不到境内的点，跳过")
                continue
            name = capital_name(country["name"], suffix)
            call("edit.set_capital", entity=country["id"], name=name, lon=round(at[0], 3), lat=round(at[1], 3))
            tell("plugin.log", message=f"{country['name']}：新建首都 {name}")
            done += 1
            made += 1
    tell("plugin.done", message=f"为 {done} 个国家设了首都，其中新建城市 {made} 座")


if __name__ == "__main__":
    try:
        main()
    except Exception as error:  # 报告失败，不让宿主空等
        tell("plugin.done", ok=False, message=str(error))
