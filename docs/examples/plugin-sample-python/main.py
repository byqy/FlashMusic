#!/usr/bin/env python3
"""FlashMusic 低耦合插件协议 Python 示例脚本。

通信协议：
- 从 stdin 读取一行 JSON 请求（包含 api_version / event / payload / config / context）
- 向 stdout 输出可选的 NDJSON 进度行：{"progress": 0.5, "message": "..."}
- 最后一行输出最终响应：{"ok": true, "effects": [...]} 或 {"ok": false, "error": "..."}
"""

import json
import sys
import time

if hasattr(sys.stdin, "reconfigure"):
    sys.stdin.reconfigure(encoding="utf-8")
if hasattr(sys.stdout, "reconfigure"):
    sys.stdout.reconfigure(encoding="utf-8")


def emit(obj: dict) -> None:
    sys.stdout.write(json.dumps(obj, ensure_ascii=False) + "\n")
    sys.stdout.flush()


def build_hub_modal(query: str, tab: str, items: list, greeting: str) -> dict:
    return {
        "id": "sample-hub",
        "title": f"{greeting} · 通用插件面板",
        "subtitle": "由插件声明式 JSON 驱动，宿主零业务硬编码",
        "width": 500,
        "height": 400,
        "state": {"tab": tab, "last_query": query},
        "body": [
            {
                "type": "chips",
                "key": "tab",
                "value": tab,
                "action_id": "switch_tab",
                "options": [
                    {"value": "search", "label": "关键词演示"},
                    {"value": "player", "label": "播放控制演示"},
                ],
            },
            {
                "type": "search_bar",
                "key": "query",
                "placeholder": "输入任意关键词演示实时进度与列表更新...",
                "value": query,
                "button_label": "执行",
                "action_id": "run_search",
            },
            {
                "type": "list",
                "empty_text": "输入关键词并点击「执行」查看通用列表渲染效果",
                "items": items,
            },
        ],
        "footer": {
            "status": f"当前标签：{tab}",
            "status_level": "info",
            "actions": [
                {"id": "toggle_play", "label": "播放 / 暂停", "style": "primary"},
                {"id": "close_me", "label": "关闭", "style": "secondary"},
            ],
        },
    }


def handle_slot_click(payload: dict, config: dict, context: dict) -> list:
    slot_id = payload.get("slot_id", "")
    greeting = config.get("greeting", "FlashMusic")

    if slot_id == "open_hub":
        return [{"type": "ui.open_modal", "modal": build_hub_modal("", "search", [], greeting)}]

    if slot_id == "quick_lyric":
        cur = context.get("current_track")
        if not cur:
            return [{"type": "ui.toast", "message": "当前没有正在播放的曲目", "level": "error"}]
        title = cur.get("title", "Unknown")
        lrc = (
            f"[00:00.00]{greeting} 示例歌词 - {title}\n"
            "[00:05.00]本歌词由外部插件通过 lyrics.save 指令写入\n"
            "[00:12.00]宿主仅负责安全落盘与实时刷新主歌词和桌面歌词\n"
        )
        return [
            {"type": "lyrics.save", "track_id": cur.get("id"), "lrc": lrc},
            {"type": "ui.toast", "message": f"已为「{title}」写入示例歌词", "level": "success"},
        ]

    if slot_id == "inspect_track":
        tr = context.get("target_track") or context.get("current_track")
        if not tr:
            return [{"type": "ui.toast", "message": "未获取到目标曲目", "level": "error"}]
        modal = {
            "id": "track-info",
            "title": "曲目详情（插件视图）",
            "subtitle": tr.get("title", ""),
            "width": 440,
            "height": 280,
            "body": [
                {"type": "text", "variant": "title", "content": f"标题：{tr.get('title', '')}"},
                {"type": "text", "variant": "muted", "content": f"ID：{tr.get('id', '')}"},
                {"type": "text", "variant": "muted", "content": f"时长：{tr.get('duration', 0)} 秒"},
                {"type": "divider"},
                {"type": "text", "variant": "body", "content": f"路径：{tr.get('path', '')}"},
            ],
            "footer": {
                "actions": [{"id": "close_me", "label": "关闭", "style": "primary"}]
            },
        }
        return [{"type": "ui.open_modal", "modal": modal}]

    return [{"type": "ui.toast", "message": f"未知槽位：{slot_id}", "level": "error"}]


def handle_ui_action(payload: dict, config: dict) -> list:
    action_id = payload.get("action_id", "")
    form = payload.get("form") or {}
    state = payload.get("state") or {}
    greeting = config.get("greeting", "FlashMusic")
    query = str(form.get("query", state.get("last_query", ""))).strip()
    tab = str(form.get("tab", state.get("tab", "search")))

    if action_id == "close_me":
        return [{"type": "ui.close_modal"}]

    if action_id == "toggle_play":
        return [
            {"type": "player.toggle"},
            {"type": "ui.toast", "message": "已切换播放状态", "level": "info"},
        ]

    if action_id == "switch_tab":
        return [
            {
                "type": "ui.update_modal",
                "modal": build_hub_modal(query, tab, [], greeting),
            }
        ]

    if action_id == "run_search":
        emit({"progress": 0.35, "message": "正在模拟处理 (35%)..."})
        time.sleep(0.15)
        emit({"progress": 0.85, "message": "整理通用列表结果 (85%)..."})
        time.sleep(0.1)
        kw = query or "Demo"
        items = [
            {
                "id": f"item_{i}",
                "title": f"{kw} · 示例条目 #{i}",
                "subtitle": f"模式：{config.get('mode', 'standard')} · 通用 ListItem 原语",
                "badge": "DEMO",
                "action_label": "选择",
                "action_id": "pick_item",
            }
            for i in range(1, 5)
        ]
        return [
            {
                "type": "ui.update_modal",
                "modal": build_hub_modal(query, tab, items, greeting),
            }
        ]

    if action_id == "pick_item":
        item_id = payload.get("item_id", "")
        return [{"type": "ui.toast", "message": f"你选择了条目：{item_id}", "level": "success"}]

    return []


def handle_hook(payload: dict, config: dict) -> list:
    if config.get("show_toast", "true") != "true":
        return []
    name = payload.get("name", "")
    if name == "on_enable":
        return [{"type": "ui.toast", "message": "示例交互插件已启用", "level": "success"}]
    if name == "on_disable":
        return [{"type": "ui.toast", "message": "示例交互插件已禁用", "level": "info"}]
    return []


def main() -> None:
    raw = sys.stdin.readline()
    if not raw.strip():
        emit({"ok": False, "error": "空请求"})
        return
    req = json.loads(raw)
    event = req.get("event", "")
    payload = req.get("payload") or {}
    config = req.get("config") or {}
    context = req.get("context") or {}

    if event == "slot_click":
        effects = handle_slot_click(payload, config, context)
    elif event == "ui_action":
        effects = handle_ui_action(payload, config)
    elif event == "hook":
        effects = handle_hook(payload, config)
    else:
        emit({"ok": False, "error": f"不支持的事件类型: {event}"})
        return

    emit({"ok": True, "effects": effects})


if __name__ == "__main__":
    main()
