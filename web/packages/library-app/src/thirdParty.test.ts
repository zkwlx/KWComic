import { describe, expect, it } from "vitest";

import {
  COMIC_PATH_PLACEHOLDER,
  isThirdPartyConfigured,
  tokenizeTemplate,
  validateThirdPartyTemplate,
} from "./thirdParty";

describe("thirdParty 模板", () => {
  it("未配置 / 缺占位符 / 引号未闭合都会被指出", () => {
    expect(isThirdPartyConfigured("   ")).toBe(false);
    expect(isThirdPartyConfigured("/usr/bin/true")).toBe(true);

    expect(validateThirdPartyTemplate("")).toBe("还没有填写第三方阅读器命令");
    expect(validateThirdPartyTemplate("/usr/bin/true")).toContain(
      COMIC_PATH_PLACEHOLDER,
    );
    expect(validateThirdPartyTemplate('/usr/bin/true "{comic_file_path}')).toBe(
      "命令模板里的引号没有闭合",
    );
    expect(
      validateThirdPartyTemplate(
        '/Applications/Panels.app/Contents/MacOS/Panels "{comic_file_path}"',
      ),
    ).toBeNull();
  });

  it("按空格切分参数并保留引号内的空格", () => {
    expect(
      tokenizeTemplate(
        '/usr/bin/open -a "/Applications/My Reader.app" --args "{comic_file_path}"',
      ),
    ).toEqual([
      "/usr/bin/open",
      "-a",
      "/Applications/My Reader.app",
      "--args",
      "{comic_file_path}",
    ]);
    expect(tokenizeTemplate("   ")).toEqual([]);
  });
});
