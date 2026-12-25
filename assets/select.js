// Selects a range of checkboxes in a list: click one box, then shift-click
// another one, and all from the first to the second are set like the second.
// The lists work without this script, one box at a time.
"use strict";
(() => {
  let last = null;
  // On the document, so that lists that arrive later are covered as well.
  document.addEventListener("click", (event) => {
    const box = event.target;
    if (!(box instanceof HTMLInputElement) || box.type !== "checkbox") return;
    if (!box.form || !box.form.classList.contains("selection")) return;
    // A first box of another list, or of an earlier page, is not found here.
    const boxes = [...box.form.querySelectorAll('input[type="checkbox"]')];
    const start = boxes.indexOf(last);
    if (event.shiftKey && start >= 0) {
      const end = boxes.indexOf(box);
      for (const other of boxes.slice(Math.min(start, end), Math.max(start, end) + 1)) {
        other.checked = box.checked;
      }
    }
    last = box;
  });
})();
