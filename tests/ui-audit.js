// Run via Runtime.evaluate with awaitPromise in a disposable UI test profile.
(async () => {
  const wait = ms => new Promise(resolve => setTimeout(resolve, ms));
  const query = selector => document.querySelector(selector);
  const check = (condition, name) => { if (!condition) throw Error(name); };
  const nav = [...document.querySelectorAll(".sections button")];
  const pages = [];
  function inspect(title) {
    check(document.body.scrollWidth <= innerWidth, "Overflow " + title + " " + innerWidth);
    const visible = [...document.querySelectorAll("main")].filter(el => el.getClientRects().length);
    check(visible.length > 0, "Missing content " + title);
    for (const main of visible) {
      check(main.scrollWidth <= main.clientWidth + 1, "Main overflow " + title + " " + innerWidth);
    }
    pages.push(title);
  }
  check(nav.length === 11, "Incomplete navigation");
  for (const button of nav) {
    button.click();
    await wait(120);
    check(button.getAttribute("aria-current") === "page", "Navigation " + button.title);
    inspect(button.title);
    if (button.title === "Очистка") {
      query(".app-page-heading button").click();
      await wait(100);
      inspect("Журнал");
    }
  }
  const themes = new Set();
  const colors = [];
  const trigger = query(".theme-settings button");
  const luminance = value => {
    const rgb = value.trim().match(/^#([a-f\d]{6})$/i);
    check(rgb, "Color " + value);
    return rgb[1].match(/../g).reduce((sum, hex, i) => {
      const n = parseInt(hex,16) / 255;
      return sum + [0.2126,0.7152,0.0722][i] * (n <= 0.04045 ? n / 12.92 : ((n + 0.055) / 1.055) ** 2.4);
    }, 0);
  };
  trigger.click();
  await wait(100);
  const previous = query(".theme-option input:checked").value;
  const groups = [...document.querySelectorAll(".theme-groups button")];
  let original;
  for (const group of groups) {
    group.click();
    await wait(65);
    for (const radio of document.querySelectorAll(".theme-option input")) {
      if (radio.value === previous) original = group;
      radio.click();
      await wait(55);
      const palette = document.documentElement.dataset.palette;
      check(radio.checked && (radio.value === palette || radio.value === "system"), radio.value);
      themes.add(radio.value);
      const modal = query(".theme-dialog[open]");
      check(modal.scrollWidth <= modal.clientWidth + 1 && modal.offsetWidth <= innerWidth, "Theme layout " + radio.value);
      const lum = key => luminance(getComputedStyle(document.documentElement).getPropertyValue("--" + key));
      for (const fg of ["text","secondary","muted"]) {
        for (const bg of ["surface","page"]) {
          const ratio = (lum(fg)+0.05)/(lum(bg)+0.05);
          if (Math.max(ratio,1/ratio) < 4.5) colors.push([palette,fg,bg,Math.max(ratio,1/ratio).toFixed(2)]);
        }
      }
    }
  }
  original.click();
  await wait(80);
  query('.theme-option input[value="' + previous + '"]').click();
  query(".theme-dialog-heading button").click();
  await wait(100);
  check(document.activeElement === trigger, "Focus did not return");
  check(themes.size === 15, "Incomplete theme coverage");
  nav[0].click();
  return {pages: pages.length, themes: themes.size, width: innerWidth, scale: devicePixelRatio, colors};
})()
