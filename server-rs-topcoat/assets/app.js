// <head> で同期的に読む小さなスクリプト (Topcoat のランタイムとは別)。
//
// 1. ダークモード: next-themes (attribute="class", enableSystem) と同じ判定。
//    localStorage の "theme" が dark / light ならそれ、無ければ OS の設定に従い、
//    <html> に dark / light クラスと color-scheme を付ける。OS の設定の変化にも追従する。
// 2. ⋮ メニュー (<details data-menu>) を、外側のクリックと Escape で閉じる
//    (Next.js 版の Headless UI の Menu と同じ閉じ方)。
(function () {
  var media = window.matchMedia("(prefers-color-scheme: dark)");
  function applyTheme() {
    var stored = null;
    try {
      stored = window.localStorage.getItem("theme");
    } catch (e) {}
    var theme =
      stored === "dark" || stored === "light" ? stored : media.matches ? "dark" : "light";
    var root = document.documentElement;
    root.classList.remove("dark", "light");
    root.classList.add(theme);
    root.style.colorScheme = theme;
  }
  applyTheme();
  media.addEventListener("change", applyTheme);

  function closeMenus(except) {
    var open = document.querySelectorAll("details[data-menu][open]");
    for (var i = 0; i < open.length; i++) {
      if (open[i] !== except) open[i].removeAttribute("open");
    }
  }
  document.addEventListener("click", function (event) {
    var target = event.target;
    closeMenus(target instanceof Element ? target.closest("details[data-menu]") : null);
  });
  document.addEventListener("keydown", function (event) {
    if (event.key === "Escape") closeMenus(null);
  });
})();
