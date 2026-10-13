// 官网脚本：从 GitHub 取最新 Release 的版本号，并把下载按钮切到固定资产名直链
// （releases/latest/download/KWComic.dmg，由 .github/workflows/release.yml 保证命名）。
// 取不到时保持 HTML 里的兜底链接（releases/latest 页面），页面功能不受影响。
(function () {
  var REPO = "zkwlx/KWComic";
  var DOWNLOAD_URL = "https://github.com/" + REPO + "/releases/latest/download/KWComic.dmg";
  var versionSlots = document.querySelectorAll("[data-latest-version]");
  if (!versionSlots.length) return;

  fetch("https://api.github.com/repos/" + REPO + "/releases/latest", {
    headers: { Accept: "application/vnd.github+json" }
  })
    .then(function (res) {
      if (!res.ok) throw new Error("HTTP " + res.status);
      return res.json();
    })
    .then(function (release) {
      if (!release || !release.tag_name) return;
      versionSlots.forEach(function (el) {
        el.textContent = release.tag_name;
      });
      document.querySelectorAll("[data-download]").forEach(function (link) {
        link.href = DOWNLOAD_URL;
      });
    })
    .catch(function () {
      /* 保底：按钮仍指向 Releases 页面 */
    });
})();
