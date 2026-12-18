"use strict";

// Russian lives in the page itself so the links and instructions also work without JS.
const translations = {
  en: {
    title: "WEngine-Plus — Steam Workshop wallpapers for Wallpaper Engine",
    description: "Find, download and unpack Steam Workshop wallpapers inside Wallpaper Engine. A free extension for Windows 10 and 11.",
    nav: "Navigation",
    features: "Features",
    install: "Installation",
    language: "Language",
    menu: "Menu",
    changes: "What’s new",
    intro: "Find, download and unpack wallpapers from Steam Workshop right inside Wallpaper Engine.",
    download: "Download for Windows",
    zip: "Portable ZIP",
    free: "Free",
    source: "Open source",
    gallery: "Change wallpaper",
    prev: "Previous wallpaper",
    moon: "Moonlit valley",
    city: "Neon rain",
    sunset: "Sunset train",
    next: "Next wallpaper",
    browse: "Workshop search",
    browseInfo: "Filter wallpapers by tag, browse collections and find more work by your favorite creators.",
    batch: "Batch downloads",
    batchInfo: "Paste up to 200 Workshop links or IDs into the launcher. Download up to three wallpapers at a time.",
    extract: "Scene extraction",
    extractInfo: "Extract textures and other files from .pkg archives for a single scene or several at once.",
    how: "How to install",
    step1: "Run the installer or unzip the portable archive and open WEngine-Plus.exe.",
    step2: "Check the Wallpaper Engine path on the Overview tab. If the launcher couldn’t locate it, select the folder manually.",
    step3: "Click “Enable WEngine-Plus”. The launcher updates the interface files and restarts Wallpaper Engine if it’s running.",
    guide: "Read the full guide",
    questions: "Common questions",
    requirements: "Which versions are supported?",
    requirementsInfo: "You need Windows 10 or 11 (x64) and a Steam installation of Wallpaper Engine. Version 2.9.23 is fully supported. Some features may behave differently on other versions.",
    steam: "Does Steam need to be running?",
    steamInfo: "You can close the Steam client. Browsing and downloading wallpapers requires internet access. Some Workshop items require signing into Steam in the launcher settings.",
    portable: "How is the portable version different?",
    portableInfo: "Run the portable version directly from the extracted folder. The installer adds a Start menu shortcut and an uninstaller. Both versions store settings in %LOCALAPPDATA%\\WEngine-Plus.",
    disable: "How do I restore the original interface?",
    disableInfo: "On the Overview tab, click “Disable WEngine-Plus”. The launcher restores the original interface files, stops the background service and removes its startup entry. Your wallpapers and settings are kept.",
    releases: "All releases",
    issues: "Report an issue",
    disclaimer: "WEngine-Plus is an independent project with no affiliation to Valve or the developers of Wallpaper Engine.",
  },
  zh: {
    title: "WEngine-Plus — 在 Wallpaper Engine 中浏览 Steam 创意工坊壁纸",
    description: "直接在 Wallpaper Engine 中搜索、下载和解包 Steam 创意工坊壁纸。适用于 Windows 10 和 11 的免费扩展。",
    nav: "导航",
    features: "功能",
    install: "安装",
    language: "语言",
    menu: "菜单",
    changes: "更新内容",
    intro: "直接在 Wallpaper Engine 中搜索、下载和解包来自 Steam 创意工坊的壁纸。",
    download: "下载 Windows 版",
    zip: "便携版 ZIP",
    free: "免费",
    source: "开源",
    gallery: "切换壁纸",
    prev: "上一张壁纸",
    moon: "月下山谷",
    city: "霓虹夜雨",
    sunset: "落日列车",
    next: "下一张壁纸",
    browse: "创意工坊搜索",
    browseInfo: "按标签筛选壁纸，浏览合集，发现喜爱作者的更多作品。",
    batch: "批量下载",
    batchInfo: "一次可在启动器中粘贴多达 200 个创意工坊链接或 ID，最多同时下载 3 张壁纸。",
    extract: "场景解包",
    extractInfo: "从 .pkg 文件中提取纹理和其他资源，支持单个或多个场景同时解包。",
    how: "如何安装",
    step1: "运行安装程序，或解压便携版 ZIP 文件并打开 WEngine-Plus.exe。",
    step2: "在「概览」中确认 Wallpaper Engine 的路径。如果启动器未找到安装目录，请手动选择文件夹。",
    step3: "点击「启用 WEngine-Plus」。启动器会更新界面文件，并在 Wallpaper Engine 运行时将其重启。",
    guide: "查看完整指南",
    questions: "常见问题",
    requirements: "支持哪些版本？",
    requirementsInfo: "需要 Windows 10 或 11（x64）以及通过 Steam 安装的 Wallpaper Engine。保证支持 2.9.23 版本。在其他版本上，部分功能可能表现不同。",
    steam: "需要运行 Steam 吗？",
    steamInfo: "可以关闭 Steam 客户端。浏览和下载壁纸需要联网。查看部分创意工坊内容时，需要在启动器设置中登录 Steam。",
    portable: "便携版有什么区别？",
    portableInfo: "便携版可直接从解压后的文件夹运行。安装版会添加开始菜单快捷方式和卸载程序。两个版本都将设置保存在 %LOCALAPPDATA%\\WEngine-Plus 中。",
    disable: "如何还原原始界面？",
    disableInfo: "在「概览」中点击「停用 WEngine-Plus」。启动器会恢复原始界面文件，停止后台服务并移除自启动项。壁纸和设置会保留。",
    releases: "所有版本",
    issues: "反馈问题",
    disclaimer: "WEngine-Plus 是独立项目，与 Valve 或 Wallpaper Engine 的开发者无关联。",
  },
};

const lang = new URLSearchParams(location.search).get("lang");
if (lang === "en" || lang === "zh") {
  const copy = translations[lang];
  document.documentElement.lang = lang === "zh" ? "zh-Hans" : lang;
  document.title = copy.title;
  document.querySelector('meta[name="description"]').content = copy.description;
  for (const element of document.querySelectorAll("[data-text]")) {
    element.textContent = copy[element.dataset.text];
  }
  for (const element of document.querySelectorAll("[data-label]")) {
    element.setAttribute("aria-label", copy[element.dataset.label]);
  }
  document.querySelector("#locale").textContent = lang.toUpperCase();
  document.querySelector(".languages [aria-current]").removeAttribute("aria-current");
  document.querySelector(`.languages [href="?lang=${lang}"]`).setAttribute("aria-current", "true");
  document.querySelector(".readme").href =
    "https://github.com/psyattack/WEngine-Plus/blob/main/" + (lang === "zh" ? "README.zh.md" : "README.md");
}

const menu = document.querySelector(".menu");
const nav = document.querySelector("#nav");
const locale = document.querySelector(".locale");
menu.hidden = false;
function showMenu(open) {
  nav.classList.toggle("open", open);
  menu.setAttribute("aria-expanded", String(open));
}
menu.addEventListener("click", (event) => {
  const open = !nav.classList.contains("open");
  showMenu(open);
  if (open && event.detail === 0) nav.querySelector("a").focus();
});
matchMedia("(max-width: 740px)").addEventListener("change", () => showMenu(false));
document.addEventListener("click", (event) => {
  if (!menu.contains(event.target)) showMenu(false);
  if (!locale.contains(event.target)) locale.open = false;
});
document.addEventListener("keydown", (event) => {
  if (event.key !== "Escape") return;
  if (locale.open) {
    locale.open = false;
    locale.querySelector("summary").focus();
  }
  if (nav.classList.contains("open")) {
    showMenu(false);
    menu.focus();
  }
});

const hero = document.querySelector(".hero");
const gallery = document.querySelector(".gallery");
const thumbs = [...gallery.querySelectorAll(".thumb")];
let current = 0;
function selectScene(index) {
  current = (index + thumbs.length) % thumbs.length;
  hero.dataset.scene = thumbs[current].dataset.scene;
  thumbs.forEach((thumb, i) => thumb.setAttribute("aria-pressed", String(i === current)));
}
thumbs.forEach((thumb, i) => thumb.addEventListener("click", () => selectScene(i)));
gallery.querySelector(".prev").addEventListener("click", () => selectScene(current - 1));
gallery.querySelector(".next").addEventListener("click", () => selectScene(current + 1));
gallery.addEventListener("keydown", (event) => {
  if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
  event.preventDefault();
  selectScene(current + (event.key === "ArrowRight" ? 1 : -1));
  thumbs[current].focus();
});
let swipeStart;
hero.addEventListener("pointerdown", (event) => {
  if (event.pointerType === "touch" && !event.target.closest("a, button, summary")) {
    swipeStart = event;
  }
});
hero.addEventListener("pointercancel", () => { swipeStart = null; });
hero.addEventListener("pointerup", (event) => {
  if (swipeStart?.pointerId !== event.pointerId) return;
  const dx = event.clientX - swipeStart.clientX;
  const dy = event.clientY - swipeStart.clientY;
  swipeStart = null;
  if (Math.abs(dx) > 50 && Math.abs(dx) > Math.abs(dy)) {
    selectScene(current + (dx < 0 ? 1 : -1));
  }
});
gallery.hidden = false;

// Only link to files present in the published release. Keep the release page as
// the default destination if the API is unreachable or rate limited.
async function loadRelease() {
  const response = await fetch("https://api.github.com/repos/psyattack/WEngine-Plus/releases/latest", {
    credentials: "omit",
    referrerPolicy: "no-referrer",
  });
  if (!response.ok) return;
  const release = await response.json();
  const tag = release.tag_name;
  if (!/^v\d+\.\d+\.\d+$/.test(tag)) return;
  const badge = document.querySelector(".release-tag");
  badge.textContent = tag;
  badge.hidden = false;
  const assets = {
    setup: `WEngine-Plus-Setup-${tag.slice(1)}-Windows-x64.exe`,
    portable: `WEngine-Plus-${tag}-Windows-x64.zip`,
  };
  for (const link of document.querySelectorAll("[data-asset]")) {
    const name = assets[link.dataset.asset];
    if (release.assets.some((asset) => asset.name === name)) {
      link.href = `https://github.com/psyattack/WEngine-Plus/releases/download/${tag}/${name}`;
    }
  }
}
loadRelease().catch(() => { /* The static links still work. */ });
