import assert from "node:assert/strict";
import { mkdtemp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import os from "node:os";
import path from "node:path";
import test from "node:test";

import evinDocs from "./vite.js";

test("Vite virtual module imports page and asset artifacts from the generated package", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "everyinit-vite-"));
  const output = path.join(root, "dist", "docs-data");
  await mkdir(path.join(output, "pages"), { recursive: true });
  await mkdir(path.join(output, "assets", "v1-en"), { recursive: true });
  await mkdir(path.join(output, "search", "v1"), { recursive: true });
  await writeFile(path.join(output, "assets", "v1-en", "logo.png"), "image");
  await writeFile(path.join(output, "search", "v1", "en.bin"), "binary-index");
  const manifest = {
    schema: "evin.docs.manifest/v1",
    assets: "assets.json",
    search_indexes: [
      {
        version: "v1",
        locale: "en",
        path: "search/v1/en.bin",
        byte_length: 12,
        sha256: "a".repeat(64),
      },
    ],
    routes: [{ path: "/", page_id: "page-home", page_file: "pages/home.json" }],
  };
  await writeFile(path.join(output, "manifest.json"), JSON.stringify(manifest));
  await writeFile(
    path.join(output, "pages", "home.json"),
    JSON.stringify({
      schema: "evin.docs.page/v1",
      id: "page-home",
      route: "/",
    }),
  );
  await writeFile(
    path.join(output, "assets.json"),
    JSON.stringify({
      "page-home": { "/logo.png": "assets/v1-en/logo.png" },
    }),
  );

  try {
    const plugin = evinDocs({
      command: [],
      manifest: "dist/docs-data/manifest.json",
      watch: [],
    });
    plugin.configResolved({ root });
    await plugin.buildStart();
    const resolvedId = plugin.resolveId("virtual:evin/docs");
    const code = await plugin.load(resolvedId);
    const searchId = plugin.resolveId("virtual:evin/search");
    const searchCode = await plugin.load(searchId);

    assert.match(code, /createDocsRuntime\(manifest, pages, assets\)/);
    assert.match(code, /\/logo\.png": asset1/);
    assert.match(code, /assets\/v1-en\/logo\.png/);
    assert.match(searchCode, /loadSearchIndex\(version, locale\)/);
    assert.match(searchCode, /decodeSearchIndex\(bytes\)/);
    assert.match(searchCode, /search\/v1\/en\.bin\?url/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("Vite adapter coalesces docs changes and refreshes both virtual modules", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "everyinit-vite-watch-"));
  const output = path.join(root, "dist", "docs-data");
  const source = path.join(root, "docs", "guide.md");
  const counter = path.join(root, "build-count.txt");
  const failMarker = path.join(root, "fail-build");
  await mkdir(path.join(output, "pages"), { recursive: true });
  await mkdir(path.dirname(source), { recursive: true });
  await writeFile(source, "# Guide\n");
  await writeFile(
    path.join(output, "manifest.json"),
    JSON.stringify({
      schema: "evin.docs.manifest/v1",
      assets: "assets.json",
      search_indexes: [],
      routes: [{ path: "/", page_id: "page-home", page_file: "pages/home.json" }],
    }),
  );
  await writeFile(
    path.join(output, "pages", "home.json"),
    JSON.stringify({ schema: "evin.docs.page/v1", id: "page-home" }),
  );
  await writeFile(path.join(output, "assets.json"), JSON.stringify({}));

  const script = `const fs = require("node:fs"); if (fs.existsSync(${JSON.stringify(failMarker)})) process.exit(1); fs.appendFileSync(${JSON.stringify(counter)}, "x"); setTimeout(() => {}, 100);`;
  const plugin = evinDocs({
    command: [process.execPath, "-e", script],
    cwd: root,
    manifest: "dist/docs-data/manifest.json",
    watch: ["docs"],
  });
  const invalidated = [];
  const reloads = [];
  const errors = [];
  let restarts = 0;
  const modules = new Map([
    ["\0virtual:evin/docs", { id: "\0virtual:evin/docs" }],
    ["\0virtual:evin/search", { id: "\0virtual:evin/search" }],
  ]);
  plugin.configResolved({ root });
  plugin.configureServer({
    watcher: { add() {} },
    moduleGraph: {
      getModuleById: (id) => modules.get(id),
      invalidateModule: (module) => invalidated.push(module.id),
    },
    ws: { send: (message) => reloads.push(message) },
    restart: async () => {
      restarts += 1;
    },
    config: { logger: { info() {}, error: (message) => errors.push(message) } },
  });

  try {
    await plugin.buildStart();
    const oldDocs = await plugin.load(plugin.resolveId("virtual:evin/docs"));
    const oldSearch = await plugin.load(plugin.resolveId("virtual:evin/search"));
    const first = await plugin.handleHotUpdate({ file: source });
    const second = await plugin.handleHotUpdate({ file: source });
    assert.deepEqual(first, []);
    assert.deepEqual(second, []);

    for (let attempt = 0; attempt < 40 && reloads.length === 0; attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 25));
    }

    assert.equal((await readFile(counter, "utf8")).length, 3);
    assert.deepEqual(invalidated, ["\0virtual:evin/docs", "\0virtual:evin/search"]);
    assert.deepEqual(reloads, [{ type: "full-reload" }]);
    assert.deepEqual(errors, []);
    assert.equal(await plugin.load(plugin.resolveId("virtual:evin/docs")), oldDocs);
    assert.equal(await plugin.load(plugin.resolveId("virtual:evin/search")), oldSearch);

    const manifestPath = path.join(output, "manifest.json");
    const updatedManifest = JSON.parse(await readFile(manifestPath, "utf8"));
    updatedManifest.routes[0].path = "/new-guide";
    await writeFile(manifestPath, JSON.stringify(updatedManifest));
    await plugin.handleHotUpdate({ file: source });
    for (let attempt = 0; attempt < 40 && restarts === 0; attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    assert.equal(restarts, 1);
    assert.equal(reloads.length, 1);
    assert.equal((await readFile(counter, "utf8")).length, 4);

    await writeFile(failMarker, "fail");
    await plugin.handleHotUpdate({ file: source });
    for (let attempt = 0; attempt < 40 && errors.length === 0; attempt += 1) {
      await new Promise((resolve) => setTimeout(resolve, 25));
    }
    assert.equal(errors.length, 1);
    assert.equal(invalidated.length, 2);
    assert.equal(reloads.length, 1);
    assert.match(await plugin.load(plugin.resolveId("virtual:evin/docs")), /createDocsRuntime/);
    assert.match(await plugin.load(plugin.resolveId("virtual:evin/search")), /decodeSearchIndex/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("Vite adapter rejects assets that escape the generated package", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "everyinit-vite-"));
  const output = path.join(root, "dist", "docs-data");
  await mkdir(path.join(output, "pages"), { recursive: true });
  await writeFile(
    path.join(output, "manifest.json"),
    JSON.stringify({
      schema: "evin.docs.manifest/v1",
      assets: "assets.json",
      search_indexes: [],
      routes: [{ path: "/", page_id: "page-home", page_file: "pages/home.json" }],
    }),
  );
  await writeFile(
    path.join(output, "pages", "home.json"),
    JSON.stringify({
      schema: "evin.docs.page/v1",
      id: "page-home",
    }),
  );
  await writeFile(
    path.join(output, "assets.json"),
    JSON.stringify({
      "page-home": { "/unsafe.png": "../../outside.png" },
    }),
  );

  try {
    const plugin = evinDocs({ command: [], manifest: "dist/docs-data/manifest.json", watch: [] });
    plugin.configResolved({ root });
    await assert.rejects(plugin.buildStart(), /Invalid Evin asset path/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("Vite virtual module imports generated diagram SVG as source", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "everyinit-vite-"));
  const output = path.join(root, "dist", "docs-data");
  await mkdir(path.join(output, "pages"), { recursive: true });
  await mkdir(path.join(output, "diagrams", "page-home"), { recursive: true });
  await writeFile(
    path.join(output, "diagrams", "page-home", "overview.svg"),
    '<svg id="overview"></svg>',
  );
  await writeFile(
    path.join(output, "manifest.json"),
    JSON.stringify({
      schema: "evin.docs.manifest/v1",
      assets: "assets.json",
      search_indexes: [],
      routes: [{ path: "/", page_id: "page-home", page_file: "pages/home.json" }],
    }),
  );
  await writeFile(
    path.join(output, "pages", "home.json"),
    JSON.stringify({
      schema: "evin.docs.page/v1",
      id: "page-home",
      page: {
        ast: [{ type: "Diagram", id: "overview", svg_path: "diagrams/page-home/overview.svg" }],
      },
    }),
  );
  await writeFile(path.join(output, "assets.json"), JSON.stringify({}));

  try {
    const plugin = evinDocs({ command: [], manifest: "dist/docs-data/manifest.json", watch: [] });
    plugin.configResolved({ root });
    await plugin.buildStart();
    const code = await plugin.load(plugin.resolveId("virtual:evin/docs"));
    assert.match(code, /overview\.svg\?raw/);
    assert.match(code, /const diagrams = \{ "page-home": \{ "overview": diagram0 \} \}/);
    assert.match(code, /createDocsRuntime\(manifest, pages, assets\), diagrams/);
    assert.match(code, /export \{ manifest, pages, assets, diagrams \}/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});

test("Vite adapter rejects search artifacts that escape the generated package", async () => {
  const root = await mkdtemp(path.join(os.tmpdir(), "everyinit-vite-"));
  const output = path.join(root, "dist", "docs-data");
  await mkdir(path.join(output, "pages"), { recursive: true });
  await writeFile(
    path.join(output, "manifest.json"),
    JSON.stringify({
      schema: "evin.docs.manifest/v1",
      assets: "assets.json",
      search_indexes: [
        {
          version: "v1",
          locale: "en",
          path: "../../outside.bin",
          byte_length: 1,
          sha256: "a".repeat(64),
        },
      ],
      routes: [{ path: "/", page_id: "page-home", page_file: "pages/home.json" }],
    }),
  );
  await writeFile(
    path.join(output, "pages", "home.json"),
    JSON.stringify({ schema: "evin.docs.page/v1", id: "page-home" }),
  );
  await writeFile(path.join(output, "assets.json"), JSON.stringify({}));

  try {
    const plugin = evinDocs({ command: [], manifest: "dist/docs-data/manifest.json", watch: [] });
    plugin.configResolved({ root });
    await assert.rejects(plugin.buildStart(), /Invalid Evin search artifact path/);
  } finally {
    await rm(root, { recursive: true, force: true });
  }
});
