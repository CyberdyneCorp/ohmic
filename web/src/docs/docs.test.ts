/** The pages as they are built, and what the scripts on them compute. */

import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { beforeAll, describe, expect, test } from "vitest";
import { root } from "../../scripts/docs/address";
import { readDecks } from "../../scripts/docs/claims";
import { fileName, filesFor, readFiles } from "../../scripts/docs/files";
import { codeHtml } from "../../scripts/docs/highlight";
import { pageHtml } from "../../scripts/docs/layout";
import { render, runsHere } from "../../scripts/docs/markdown";
import { codeBlocks } from "../../scripts/docs/programs";
import { buildSite, listedLinks, type Site } from "../../scripts/docs/site";
import { explainStatement } from "../editor/hover";
import { referenceAddress } from "../editor/reference/address";
import { COMMANDS, ELSEWHERE } from "../editor/reference/commands";
import { ELEMENTS } from "../editor/reference/elements";
import { CODE_MODELS, DEVICE_MODELS } from "../editor/reference/models";
import { decodeCircuit } from "../site/simulator/link";
import { search } from "./search";
import { slug, slugger } from "./slug";
import { divisions } from "./views";

const nowhere = { link: (href: string) => href, picture: () => "<svg><path/></svg>" };

describe("the site", () => {
  let site: Site;
  beforeAll(async () => {
    site = await buildSite();
  });

  test("every link leads somewhere, and every page is listed", () => {
    expect(site.problems).toEqual([]);
    expect(site.parts.map(({ name }) => name)).toEqual([
      ...["Learn SPICE", "The SPICE language", "Verilog-A and Verilog-AMS", "Simulating a board", "Simulating a chip"],
      ...["Guide", "Reference", "Library", "Project"],
    ]);
    expect(new Set(site.pages.map(({ path }) => path)).size).toBe(site.pages.length);
  });

  test("each course of the tutorial has its lessons, in the order of its list", () => {
    const [learn, language, verilog, board, chip] = site.parts.map(({ pages }) => pages.map(({ path }) => path));
    expect(learn?.slice(0, 2)).toEqual(["tutorial", "tutorial/first-circuit"]);
    expect(learn?.at(-1)).toBe("tutorial/next-steps");
    expect(language?.[0]).toBe("tutorial/spice-language/form");
    expect(language).toHaveLength(6);
    expect(verilog?.[0]).toBe("tutorial/verilog-ams/first-module");
    expect(verilog?.[6]).toBe("tutorial/verilog-ams/mixed-simulation");
    expect(verilog?.at(-1)).toBe("tutorial/verilog-ams/buck-converter");
    expect(verilog).toHaveLength(17);
    expect(readFileSync(join(root, "docs/tutorial/README.md"), "utf8")).toContain("Seventeen lessons teach both.");
    expect(board?.[0]).toBe("tutorial/boards/drawing");
    expect(board).toHaveLength(7);
    expect(chip?.[0]).toBe("tutorial/chips/open-pdk");
    expect(chip).toHaveLength(5);
  });

  test("the main page links to pages and headings that exist", () => {
    const known = new Set(site.pages.map(({ path }) => `docs/${path && `${path}/`}`));
    const folder = join(root, "web/src/site/page");
    const html = readdirSync(folder).map((file) => readFileSync(join(folder, file), "utf8")).join("");
    const links = [...html.matchAll(/href="(docs\/[^"]*)"/g)].map(([, href]) => href);
    expect(links.length).toBeGreaterThan(10);
    expect(links.filter((href) => !known.has(href ?? ""))).toEqual([]);
    expect(html).not.toMatch(/blob\/main\/docs/);
  });

  test("the editor links to entries that exist", () => {
    const anchors = new Set(
      site.pages.flatMap(({ path, content }) =>
        content.headings.map(({ anchor }) => `${import.meta.env.BASE_URL}docs/${path}/#${anchor}`),
      ),
    );
    const addresses = [
      ...[...COMMANDS, ...ELSEWHERE].map(({ name }) => explainStatement(`.${name}`)?.address),
      ...ELEMENTS.map(({ letter }) => explainStatement(`${letter}1`)?.address),
      ...DEVICE_MODELS.map(({ title }) => referenceAddress("models", title)),
      ...CODE_MODELS.map(({ title }) => referenceAddress("code-models", title)),
    ];
    expect(addresses.filter((address) => !anchors.has(address ?? ""))).toEqual([]);
  });

  test("no row of a table is left outside of it", () => {
    // A blank line ends a table, and the rows after it become a paragraph.
    const files = readdirSync(join(root, "docs"), { recursive: true }).map(String);
    const stray = files.filter((file) => file.endsWith(".md")).flatMap((file) => {
      const lines = readFileSync(join(root, "docs", file), "utf8").split("\n");
      const isLost = (line: string, at: number) =>
        line.startsWith("| ") && !lines[at - 1]?.startsWith("|") && !/^\|\s*:?-/.test(lines[at + 1] ?? "");
      return lines.filter(isLost).map((line) => `${file}: ${line}`);
    });
    expect(stray).toEqual([]);
  });

  test("a page has its title, its place and its neighbours", () => {
    const page = site.pages.find(({ path }) => path === "guide/netlist");
    if (!page) throw new Error("no page");
    const [, body = ""] = /<body>([\s\S]*)<\/body>/.exec(pageHtml(site, page)) ?? [];
    document.body.innerHTML = body.replace(/<script.*<\/script>/, "");
    expect(document.querySelectorAll("h1")).toHaveLength(1);
    expect(document.querySelector("[aria-current]")?.textContent).toBe("Netlist reference");
    expect(document.querySelector('[rel="prev"]')?.getAttribute("href")).toBe("/ohmic/docs/guide/getting-started/");
    expect(document.querySelector('[rel="next"]')?.getAttribute("href")).toBe("/ohmic/docs/guide/mixed-signal/");
    expect(document.querySelector('a[href$="/blob/main/docs/guide/netlist.md"]')).not.toBeNull();
  });
});

test("programs in the library pages are tested", () => {
  const session = readFileSync(join(root, "crates/ohmic-session/src/lib.rs"), "utf8");
  const folder = join(root, "docs/library");
  const files = readdirSync(folder).filter((file) => readFileSync(join(folder, file), "utf8").includes("```rust"));
  expect(files.length).toBeGreaterThan(0);
  expect(files.filter((file) => !session.includes(`docs/library/${file}")`))).toEqual([]);
});

test("a library page names every crate that its programs need", () => {
  const read = (file: string) => readFileSync(join(root, "docs/library", file), "utf8");
  const needed = (text: string) => [...text.matchAll(/^```toml\n([\s\S]*?)^```$/gm)].map(([, toml]) => toml).join();
  const first = needed(read("README.md"));
  for (const file of readdirSync(join(root, "docs/library")).filter((file) => file.endsWith(".md"))) {
    const known = first + needed(read(file));
    for (const { language, text } of codeBlocks(read(file))) {
      if (language !== "rust") continue;
      for (const [, name = ""] of text.matchAll(/\b(ohmic_\w+)::/g)) {
        expect(known, `${file} uses ${name}`).toContain(`${name.replaceAll("_", "-")} = `);
      }
    }
  }
});

test("anchors are those of GitHub", () => {
  expect(slug("Harmonic balance: are there enough harmonics?")).toBe("harmonic-balance-are-there-enough-harmonics");
  expect(slug("S-parameters")).toBe("s-parameters");
  const next = slugger();
  expect([next("Limits"), next("Limits"), next("Limits")]).toEqual(["limits", "limits-1", "limits-2"]);
});

test("a list names pages by the links that start its items", () => {
  const text = "See [this](a.md).\n\n1. [First](b.md): about\n2. Then [no](c.md)\n\n- [Last](d.md)\n";
  expect(listedLinks(text)).toEqual([
    { href: "b.md", text: "First" },
    { href: "d.md", text: "Last" },
  ]);
});

describe("Markdown", () => {
  test("a whole netlist has a link that holds it, and text stays text", async () => {
    const netlist = "a <b> & c\nR1 a 0 1\n.op";
    const { html } = await render(`# T\n\n\`\`\`spice deck\n${netlist}\n\`\`\`\n`, nowhere);
    document.body.innerHTML = html;
    expect(document.querySelector(".deck")?.textContent?.trimEnd()).toBe(netlist);
    expect(document.querySelector("b")).toBeNull();
    const [, packed = ""] = /circuit=(.+)$/.exec(document.querySelector("a")?.getAttribute("href") ?? "") ?? [];
    expect(await decodeCircuit(packed)).toEqual({ kind: "netlist", netlist: { text: `${netlist}\n`, files: {} } });
  });

  test("a netlist takes the files of its page along", async () => {
    const file = "module r(a, b);\nendmodule\n";
    const text = `# T\n\n\`\`\`verilog file=r.va\n${file}\`\`\`\n\n\`\`\`spice deck\nt\n.hdl "r.va"\n.op\n\`\`\`\n`;
    const { html } = await render(text, nowhere);
    document.body.innerHTML = html;
    expect(document.querySelector("[data-file='r.va'] pre")?.textContent).toBe(file.trimEnd());
    expect(document.querySelector<HTMLElement>("[data-circuit]")?.dataset["circuit"]).toBe("r.va");
    const [, packed = ""] = /circuit=(.+)$/.exec(document.querySelector("a")?.getAttribute("href") ?? "") ?? [];
    expect(await decodeCircuit(packed)).toMatchObject({ netlist: { files: { "r.va": file } } });
  });

  test("a netlist that no link can hold stops the build", async () => {
    const noise = Array.from({ length: 3000 }, (_, i) => `* ${Math.sin(i)}`).join("\n");
    await expect(render(`# T\n\n\`\`\`spice deck\nLong\n${noise}\n\`\`\`\n`, nowhere)).rejects.toThrow("too long for a link: Long");
  });

  test("a netlist with a script cannot run in the page", async () => {
    const { html } = await render("# T\n\n```spice deck\nt\n.control\nop\n.endc\n```\n", nowhere);
    expect(html).not.toContain("data-circuit");
    expect(html).toContain("Only the program");
  });

  test("comments vanish, and other HTML is refused", async () => {
    const { html, sections } = await render("# T\n\nIt is 3 V<!-- = op v(a) -->.\n\n<!-- note -->\n", nowhere);
    expect(html).toContain("It is 3\u00a0V.");
    expect(html).not.toContain("<!--");
    expect(sections[0]?.text).toBe("It is 3 V.");
    await expect(render("# T\n\na <b>c</b>\n", nowhere)).rejects.toThrow("not supported");
  });

  test("an answer opens on demand", async () => {
    const answer = "<details>\n<summary>Answer</summary>\n\nIt is `1`.\n\n</details>\n";
    const { html, sections } = await render(`# T\n\n${answer}\nText\n`, nowhere);
    document.body.innerHTML = html;
    expect(document.querySelector("details summary")?.textContent).toBe("Answer");
    expect(document.querySelector("details p code")?.textContent).toBe("1");
    expect(document.querySelectorAll("body > p")).toHaveLength(1);
    expect(sections[0]?.text).toContain("It is 1.");
    await expect(render(`# T\n\n${answer.replace("</details>", "")}`, nowhere)).rejects.toThrow("not closed");
  });

  test("drawings are described and have no scripts", async () => {
    const { html } = await render('# T\n\n![A "part"](x.svg)\n', nowhere);
    expect(html).toContain('aria-label="A &quot;part&quot;"');
    const bad = { ...nowhere, picture: () => "<svg onload='x()'></svg>" };
    await expect(render("# T\n\n![A](x.svg)\n", bad)).rejects.toThrow("must not");
  });

  test("code keeps every letter", () => {
    const code = 'let a = "x // <y>"; // it\'s\nfn f<\'a>(b: &\'a str) -> f64 { 1.5e-3 }\n';
    document.body.innerHTML = `<pre>${codeHtml(code, "rust")}</pre>`;
    expect(document.body.textContent).toBe(code);
    expect(document.querySelector(".code-string")?.textContent).toBe('"x // <y>"');
    expect(document.querySelector(".code-comment")?.textContent).toBe("// it's");
    document.body.innerHTML = codeHtml("connectmodule a(d);\n    logic d;", "verilog");
    const words = [...document.querySelectorAll(".code-keyword")].map((word) => word.textContent);
    expect(words).toEqual(["connectmodule", "logic"]);
    expect(() => codeHtml("", "cobol")).toThrow("cobol");
  });
});

describe("files in the text", () => {
  const files = { "a.va": "`include \"b.inc\"\n", "b.inc": "real x;\n", "xa.va": "", "c.lib": "* c\n" };

  test("a block names its file, once", () => {
    expect(fileName("verilog file=a.va")).toBe("a.va");
    expect(fileName("verilog")).toBeNull();
    expect(() => fileName("verilog file=../a.va")).toThrow("no name for a file");
    const block = "```spice file=c.lib\n* c\n```\n";
    expect(readFiles(`# T\n\n${block}`)).toEqual({ "c.lib": "* c\n" });
    expect(() => readFiles(block + block)).toThrow("two files called c.lib");
  });

  test("a netlist gets the files it names, and those that they name", () => {
    expect(Object.keys(filesFor('t\n.hdl "a.va"', files))).toEqual(["a.va", "b.inc"]);
    expect(Object.keys(filesFor("t\n.include C.LIB", files))).toEqual(["c.lib"]);
    expect(filesFor("t\n.op", files)).toEqual({});
  });

  test("a netlist whose module is not on the page needs the program", () => {
    expect(runsHere('t\n.hdl "a.va"', files)).toBe(true);
    expect(runsHere('t\n.hdl "d.va"', files)).toBe(false);
  });
});

describe("numbers in the text", () => {
  test("a number of another circuit comes with the files of that one", () => {
    const [a, b] = ["a", "b"].map((name) => `\`\`\`verilog file=${name}.v\n// ${name}\n\`\`\`\n\`\`\`spice deck\nt\n.hdl "${name}.v"\n\`\`\`\n`);
    const decks = readDecks(`${a}${b}1 V<!-- = top --> 2 V<!-- = circuit 1: top -->\n`);
    expect(decks[1]?.claims.map(({ files }) => Object.keys(files))).toEqual([["b.v"], ["a.v"]]);
  });

  const claims = (text: string) => readDecks(`\`\`\`spice deck\nt\n\`\`\`\n${text}`)[0]?.claims ?? [];

  test.each([
    ["693 us", 693e-6, 0.5e-6],
    ["−2.0 mA", -2e-3, 0.05e-3],
    ["about **1,200**", 1200, 0.5],
    ["4.8 %", 0.048, 0.0005],
    ["1.59 kHz", 1590, 5],
    ["2.5e-3 A", 2.5e-3, 0.05e-3],
    ["3 m", 3e-3, 0.5e-3],
  ])("%s", (text, value, tolerance) => {
    const [claim] = claims(`It is ${text}<!-- = x -->.`);
    expect(claim?.value).toBeCloseTo(value, 12);
    expect((claim?.tolerance ?? 0) / tolerance).toBeCloseTo(1, 4);
  });

  describe("from a changed netlist", () => {
    const deck = "t\nR1 a 0 1k\n.meas tran x max v(a)\n.meas tran y min v(a)\n.end\n";
    const netlist = (query: string) =>
      readDecks(`\`\`\`spice deck\n${deck}\`\`\`\n1 V<!-- = ${query} -->`)[0]?.claims[0]?.netlist;

    test.each([
      ["x", deck],
      ["x with r1 a 0 $&", deck.replace("R1 a 0 1k", () => "r1 a 0 $&")],
      ["x with .meas tran y pp v(a)", deck.replace("min", "pp")],
      ["x with R1 a 0 2 ; .meas tran x min v(a)", deck.replace("1k", "2").replace("max", "min")],
      ["x without R1", deck.replace("R1 a 0 1k\n", "")],
      ["x adding .op", deck.replace(".end", ".op\n.end")],
    ])("%s", (query, expected) => {
      expect(netlist(query)).toBe(expected);
    });

    test("a line that is not there, or not alone", () => {
      expect(() => netlist("x with R2 a 0 1")).toThrow("no single line");
      expect(() => netlist("x without .meas tran")).toThrow("no single line");
    });

    test("another netlist of the page", () => {
      const both = `\`\`\`spice deck\nfirst\n\`\`\`\n\`\`\`spice deck\nsecond\n\`\`\`\n`;
      const [, second] = readDecks(`${both}1 V<!-- = circuit 1: x --> and 2 V<!-- = x -->`);
      expect(second?.claims.map(({ netlist }) => netlist)).toEqual(["first\n", "second\n"]);
      expect(() => readDecks(`${both}1 V<!-- = circuit 3: x -->`)).toThrow("no circuit 3");
    });
  });

  test("the output below a netlist belongs to it", () => {
    const [deck] = readDecks("```spice deck\nt\n```\n\n```text output\nerror: a\n\n1 V\n```\n");
    expect(deck?.output).toEqual(["error: a", "1 V"]);
  });

  test("mistakes are told", () => {
    expect(() => claims("many<!-- = x -->")).toThrow("a number must stand right before");
    expect(() => readDecks("3 V<!-- = x -->")).toThrow("no netlist above");
  });
});

describe("search", () => {
  const index = [
    {
      path: "guide/a",
      title: "Lines",
      sections: [
        { heading: "", anchor: "", text: "About wires." },
        { heading: "Lossy line", anchor: "lossy-line", text: "Its losses have thermal noise (.noise)." },
      ],
    },
    { path: "b", title: "Noise", sections: [{ heading: "", anchor: "", text: "What .noise computes." }] },
  ];
  const places = (query: string) => search(index, query).map(({ path, anchor }) => path + anchor);

  test("all words must be there, and headings count most", () => {
    expect(places("noise")).toEqual(["b", "guide/alossy-line"]);
    expect(places("lossy noise")).toEqual(["guide/alossy-line"]);
    expect(places(".NOISE")).toHaveLength(2);
    expect(places("lossy transistor")).toEqual([]);
    expect(places(" ")).toEqual([]);
    expect(places("(")).toEqual(["guide/alossy-line"]);
  });

  test("the excerpt marks every second part", () => {
    expect(search(index, "thermal")[0]?.excerpt).toEqual(["Its losses have ", "thermal", " noise (.noise)."]);
  });
});

test.each([
  [[0, 1], 0, 0.2],
  [[-5, 5], -10, 2],
  [[0, 5], -1, 1],
  [[3.3, 3.3], 0, 0.5],
  [[0, 0], 0, 0.2],
])("a scale for %j has round divisions", (values, from, step) => {
  const axis = divisions([values], "V");
  expect((axis.to - axis.from) / 8).toBeCloseTo(step, 12);
  expect(axis.from).toBeLessThanOrEqual(Math.min(...values));
  expect(axis.to).toBeGreaterThanOrEqual(Math.max(...values));
  expect(Math.abs(axis.from - from)).toBeLessThanOrEqual(step + 1e-9);
});
