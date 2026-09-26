// 快捷键模型（见 docs/07 第 5 节）：键位解析 / 录制 / 冲突检测 / 持久化。
//
// 数据来源：`ShortcutAction` 默认表 + 用户在设置里的覆盖（JSON 字符串）。
// 被谁消费：`ShortcutEditor`（录制与冲突提示）与各应用的 keydown 分发。

/** 一个快捷键动作（`id` 稳定，用于持久化与冲突检测）。 */
export interface ShortcutAction {
  id: string;
  label: string;
  group: string;
  /** 默认键位（规范形式，如 `⌘⇧S`、`→`、`F11`）。 */
  defaultBinding: string;
}

/** 动作 id → 键位（规范形式）；缺省项用默认值。 */
export type ShortcutMap = Record<string, string>;

/** 解析后的键位。 */
export interface ShortcutBinding {
  key: string;
  ctrl: boolean;
  alt: boolean;
  shift: boolean;
  meta: boolean;
}

/** 系统保留键位（docs/07 第 5.3 节）：不允许分配。 */
export const RESERVED_BINDINGS: readonly string[] = [
  "⌘Q",
  "⌘H",
  "⌘M",
  "⌘Tab",
  "⌃↑",
  "⌃↓",
  "⌃←",
  "⌃→",
];

const MODIFIER_ORDER = ["⌃", "⌥", "⇧", "⌘"] as const;

/** 键盘事件 → 规范键位字符串；只按修饰键时不产生键位。 */
export function bindingFromEvent(event: {
  key: string;
  ctrlKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
  metaKey: boolean;
}): string | null {
  const key = normalizeKeyName(event.key);
  if (!isKnownKeyName(key)) return null;
  return formatBinding({
    key,
    ctrl: event.ctrlKey,
    alt: event.altKey,
    shift: event.shiftKey,
    meta: event.metaKey,
  });
}

/** 规范键位字符串（修饰键固定顺序 ⌃⌥⇧⌘ + 键名）。 */
export function formatBinding(binding: ShortcutBinding): string {
  const modifiers = MODIFIER_ORDER.filter((symbol) => isModifierEnabled(binding, symbol)).join("");
  return `${modifiers}${binding.key}`;
}

/** 规范键位字符串 → 解析结果；无法识别时返回 null。 */
export function parseBinding(raw: string): ShortcutBinding | null {
  const trimmed = raw.trim();
  if (trimmed.length === 0) return null;
  let rest = trimmed;
  const binding: ShortcutBinding = {
    key: "",
    ctrl: false,
    alt: false,
    shift: false,
    meta: false,
  };
  while (rest.length > 0 && MODIFIER_ORDER.some((symbol) => rest.startsWith(symbol))) {
    if (rest.startsWith("⌃")) binding.ctrl = true;
    if (rest.startsWith("⌥")) binding.alt = true;
    if (rest.startsWith("⇧")) binding.shift = true;
    if (rest.startsWith("⌘")) binding.meta = true;
    rest = rest.slice(1);
  }
  if (rest.length === 0) return null;
  const key = normalizeKeyName(rest);
  if (!isKnownKeyName(key)) return null;
  binding.key = key;
  return binding;
}

/** 该键位是否被系统保留。 */
export function isReservedBinding(binding: string): boolean {
  const parsed = parseBinding(binding);
  if (!parsed) return false;
  return RESERVED_BINDINGS.includes(formatBinding(parsed));
}

/**
 * 冲突检测：返回同样占用该键位的其它动作 id（大小写与修饰键顺序无关）。
 *
 * `map` 里未登记的动作用默认值补全，避免「默认键位撞新键位」漏检。
 */
export function findConflicts(
  actions: readonly ShortcutAction[],
  map: ShortcutMap,
  actionId: string,
  binding: string,
): string[] {
  const target = canonical(binding);
  if (target === null) return [];
  const conflicts: string[] = [];
  for (const action of actions) {
    if (action.id === actionId) continue;
    if (canonical(resolveBinding(action, map)) === target) conflicts.push(action.id);
  }
  return conflicts;
}

/** 动作当前生效的键位（覆盖优先，其次默认值）。 */
export function resolveBinding(action: ShortcutAction, map: ShortcutMap): string {
  const override = map[action.id];
  return typeof override === "string" && override.length > 0 ? override : action.defaultBinding;
}

/** 全部动作 → 生效键位的完整映射（用于 keydown 反查与展示）。 */
export function resolveShortcutMap(
  actions: readonly ShortcutAction[],
  map: ShortcutMap,
): ShortcutMap {
  const resolved: ShortcutMap = {};
  for (const action of actions) resolved[action.id] = resolveBinding(action, map);
  return resolved;
}

/** 键位 → 动作 id 的反查表（同一键位出现多次时保留第一个）。 */
export function bindingIndex(
  actions: readonly ShortcutAction[],
  map: ShortcutMap,
): Record<string, string> {
  const index: Record<string, string> = {};
  for (const action of actions) {
    const key = canonical(resolveBinding(action, map));
    if (key !== null && index[key] === undefined) index[key] = action.id;
  }
  return index;
}

/** 持久化：只写与默认值不同的项（设置文件保持小且可读）。 */
export function serializeShortcutMap(
  actions: readonly ShortcutAction[],
  map: ShortcutMap,
): string {
  const overrides: ShortcutMap = {};
  for (const action of actions) {
    const current = resolveBinding(action, map);
    if (current !== action.defaultBinding) overrides[action.id] = current;
  }
  return JSON.stringify(overrides);
}

/**
 * 反序列化（外部输入边界）：非法 JSON / 非法键位 / 未知动作一律忽略并记录，
 * 保证坏设置不会让界面失去全部快捷键。
 */
export function parseShortcutMap(
  raw: string,
  actions: readonly ShortcutAction[],
): { map: ShortcutMap; rejected: string[] } {
  const known = new Set(actions.map((action) => action.id));
  const map: ShortcutMap = {};
  const rejected: string[] = [];
  const trimmed = raw.trim();
  if (trimmed.length === 0) return { map, rejected };

  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    return { map, rejected: [raw] };
  }
  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { map, rejected: [raw] };
  }
  for (const [actionId, value] of Object.entries(parsed as Record<string, unknown>)) {
    if (!known.has(actionId)) {
      rejected.push(actionId);
      continue;
    }
    if (typeof value !== "string" || parseBinding(value) === null) {
      rejected.push(actionId);
      continue;
    }
    map[actionId] = value;
  }
  return { map, rejected };
}

/** 恢复默认：清掉覆盖项。 */
export function resetBinding(map: ShortcutMap, actionId: string): ShortcutMap {
  const next = { ...map };
  delete next[actionId];
  return next;
}

function isModifierEnabled(binding: ShortcutBinding, symbol: string): boolean {
  if (symbol === "⌃") return binding.ctrl;
  if (symbol === "⌥") return binding.alt;
  if (symbol === "⇧") return binding.shift;
  return binding.meta;
}

/** 事件键名归一化：空格、方向键、单字母大小写。 */
function normalizeKeyName(key: string): string {
  if (key === " " || key === "Spacebar" || key === "Space") return "Space";
  if (key === "Esc") return "Esc";
  // 方向键统一成符号形式（与 docs/07 的快捷键表一致，便于展示与持久化）
  if (key === "ArrowUp") return "↑";
  if (key === "ArrowDown") return "↓";
  if (key === "ArrowLeft") return "←";
  if (key === "ArrowRight") return "→";
  if (key.length === 1) return key.toUpperCase();
  return key;
}

/** 允许的键名：单字符，或在下表里的具名键（避免把任意字符串当键位存进设置）。 */
const NAMED_KEYS: readonly string[] = [
  "Space",
  "Esc",
  "Enter",
  "Tab",
  "Backspace",
  "Delete",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "↑",
  "↓",
  "←",
  "→",
  "F1",
  "F2",
  "F3",
  "F4",
  "F5",
  "F6",
  "F7",
  "F8",
  "F9",
  "F10",
  "F11",
  "F12",
];

function isKnownKeyName(key: string): boolean {
  return key.length === 1 || NAMED_KEYS.includes(key);
}

/** 规范化键位字符串（解析失败返回 null）。 */
function canonical(binding: string): string | null {
  const parsed = parseBinding(binding);
  return parsed ? formatBinding(parsed) : null;
}
