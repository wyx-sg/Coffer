(() => {
  try {
    const saved = localStorage.getItem("axrel.theme");
    const dark = saved === "dark" || (!saved && window.matchMedia("(prefers-color-scheme: dark)").matches);
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    if (window.location.hash.startsWith("#/menubar")) {
      document.documentElement.dataset.window = "menubar";
    }
  } catch {
    // ignore storage errors
  }
})();
