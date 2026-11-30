const CHANNELS = new Set(["canary"]);
const VERSION_PATTERN = /^v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/;
const TARGET_PATTERN = /^[A-Za-z0-9_]+(?:-[A-Za-z0-9_]+)+$/;
const PACKAGE_PATTERN = /^[A-Za-z0-9][A-Za-z0-9.+_~-]*\.(?:deb|apk|rpm|pkg\.tar\.zst)$/;
const SCHEMA_NAMES = new Set(["policy", "environment"]);

function responseHeaders(extra = {}) {
  return new Headers({
    "Access-Control-Allow-Origin": "*",
    "Access-Control-Allow-Methods": "GET, HEAD, OPTIONS",
    "Access-Control-Allow-Headers": "If-None-Match, If-Modified-Since",
    "Access-Control-Expose-Headers": "ETag, Last-Modified, Content-Length",
    "X-Content-Type-Options": "nosniff",
    ...extra,
  });
}

function objectKey(pathname: string): string | null {
  let parts;
  try {
    parts = pathname.split("/").filter(Boolean).map(decodeURIComponent);
  } catch {
    return null;
  }
  if (parts.length < 1 || parts.length > 4) return null;
  if (parts.length === 1 && parts[0].endsWith(".json")) {
    const channel = parts[0].slice(0, -".json".length);
    return CHANNELS.has(channel) ? `channels/${channel}.json` : null;
  }
  if (
    parts.length === 3 &&
    parts[0] === "schema" &&
    /^v\d+$/.test(parts[1]) &&
    SCHEMA_NAMES.has(parts[2])
  ) {
    return `schema/${parts[1]}/${parts[2]}.schema.json`;
  }
  if (parts.length < 2) return null;
  const [binary, second] = parts;
  if (binary !== "evin" && binary !== "esh") return null;

  if (parts.length !== 4 || !CHANNELS.has(second) || !VERSION_PATTERN.test(parts[2])) return null;
  const version = parts[2];
  const artifact = parts[3];
  if (artifact === "release.json" || artifact === "SHA256SUMS" || artifact === "SHA256SUMS.sig") {
    return `${binary}/${second}/${version}/${artifact}`;
  }
  const archivePrefix = `${binary}-${version}-`;
  if (artifact.startsWith(archivePrefix) && artifact.endsWith(".tar.gz")) {
    const target = artifact.slice(archivePrefix.length, -".tar.gz".length);
    return TARGET_PATTERN.test(target) ? `${binary}/${second}/${version}/${artifact}` : null;
  }
  if (
    !PACKAGE_PATTERN.test(artifact) ||
    (!artifact.startsWith(`${binary}-`) && !artifact.startsWith(`${binary}_`))
  ) {
    return null;
  }
  const releaseVersion = version.slice(1);
  const rpmVersion = releaseVersion.replaceAll("-", "~");
  const validPackageName = artifact.endsWith(".deb")
    ? artifact.startsWith(`${binary}_${releaseVersion}-`)
    : artifact.endsWith(".rpm")
      ? artifact.startsWith(`${binary}-${rpmVersion}-`)
      : artifact.startsWith(`${binary}-${releaseVersion}-`);
  if (!validPackageName) return null;
  return `${binary}/${second}/${version}/${artifact}`;
}

function contentType(key: string): string {
  if (key.startsWith("schema/")) return "application/schema+json; charset=utf-8";
  if (key.endsWith(".json")) return "application/json; charset=utf-8";
  if (key.endsWith(".tar.gz")) return "application/gzip";
  if (key.endsWith(".deb")) return "application/vnd.debian.binary-package";
  if (key.endsWith(".rpm")) return "application/x-rpm";
  if (key.endsWith(".pkg.tar.zst")) return "application/zstd";
  if (key.endsWith(".apk")) return "application/vnd.alpine.package";
  return "text/plain; charset=utf-8";
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const method = request.method.toUpperCase();
    if (method === "OPTIONS") {
      return new Response(null, { status: 204, headers: responseHeaders() });
    }
    if (method !== "GET" && method !== "HEAD") {
      return new Response("Method not allowed\n", {
        status: 405,
        headers: responseHeaders({ Allow: "GET, HEAD, OPTIONS" }),
      });
    }

    const key = objectKey(new URL(request.url).pathname);
    if (key === null) {
      return new Response("Not found\n", { status: 404, headers: responseHeaders() });
    }

    const object = await env.ARTIFACTS.get(key);
    if (object === null) {
      return new Response("Not found\n", { status: 404, headers: responseHeaders() });
    }

    const immutable = /\/v\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?\//.test(`/${key}`);
    const headers = responseHeaders({
      "Cache-Control": immutable
        ? "public, max-age=31536000, immutable"
        : "public, max-age=60, stale-while-revalidate=300",
      "Content-Type": contentType(key),
      ETag: object.httpEtag,
      "Last-Modified": object.uploaded.toUTCString(),
      "Content-Length": String(object.size),
    });
    if (/\.(?:tar\.gz|deb|rpm|apk)$/.test(key) || key.endsWith(".pkg.tar.zst")) {
      const filename = key.split("/").at(-1);
      headers.set("Content-Disposition", `attachment; filename="${filename}"`);
    }

    const ifNoneMatch = request.headers.get("If-None-Match");
    if (
      ifNoneMatch &&
      ifNoneMatch
        .split(",")
        .map((value) => value.trim())
        .includes(object.httpEtag)
    ) {
      return new Response(null, { status: 304, headers });
    }
    if (method === "HEAD") return new Response(null, { status: 200, headers });
    return new Response(object.body, { status: 200, headers });
  },
} satisfies ExportedHandler<Env>;
