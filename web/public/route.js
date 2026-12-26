// Before the first drawing, so that the page does not flash: see src/site/router.ts.
if (location.hash.split("?")[0] === "#/simulator") document.documentElement.dataset.view = "simulator";
