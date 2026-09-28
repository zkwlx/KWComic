// 第三方阅读器模板的前端校验（见 docs/05 LIB-34）。
//
// 数据来源：用户在信息面板填写的命令模板；消费方：Inspector 的保存校验与右键菜单显隐。
// 这里的规则必须与 `comic-library-core::third_party::validate_third_party_template` 保持一致。

export const COMIC_PATH_PLACEHOLDER = "{comic_file_path}";

/** 模板是否已配置（非空即认为配置过；菜单显隐用它）。 */
export function isThirdPartyConfigured(template: string): boolean {
  return template.trim() !== "";
}

/**
 * 本地校验（与后端同一套规则）：返回错误文案或 null。
 * 后端仍会再校验一次，这里只是为了在输入框旁立刻给出提示。
 */
export function validateThirdPartyTemplate(template: string): string | null {
  if (template.trim() === "") return "还没有填写第三方阅读器命令";
  if (!template.includes(COMIC_PATH_PLACEHOLDER)) {
    return `模板必须包含 ${COMIC_PATH_PLACEHOLDER}，否则程序不知道要打开哪本漫画`;
  }
  if (countUnescapedQuotes(template) % 2 !== 0) return "命令模板里的引号没有闭合";
  const tokens = tokenizeTemplate(template);
  if (tokens.length === 0 || tokens[0]?.trim() === "") return "模板里没有可执行的程序";
  return null;
}

/** 按空格切分（支持双引号包裹、`\"` 转义），与后端 tokenizer 行为一致。 */
export function tokenizeTemplate(template: string): string[] {
  const tokens: string[] = [];
  let current = "";
  let inQuotes = false;
  let escaped = false;
  for (const character of template) {
    if (escaped) {
      current += character;
      escaped = false;
      continue;
    }
    if (character === "\\" && inQuotes) {
      escaped = true;
      continue;
    }
    if (character === '"') {
      inQuotes = !inQuotes;
      continue;
    }
    if ((character === " " || character === "\t" || character === "\n") && !inQuotes) {
      if (current !== "") {
        tokens.push(current);
        current = "";
      }
      continue;
    }
    current += character;
  }
  if (current !== "") tokens.push(current);
  return tokens;
}

function countUnescapedQuotes(template: string): number {
  let count = 0;
  let escaped = false;
  for (const character of template) {
    if (escaped) {
      escaped = false;
      continue;
    }
    if (character === "\\") {
      escaped = true;
      continue;
    }
    if (character === '"') count += 1;
  }
  return count;
}
