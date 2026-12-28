/** Safari plays a video only from a server that answers byte ranges, and static assets don't, so videos pass through here. The rest of `art/` does too, because `_headers` keeps it for a year even when the answer is 404: a visitor who comes while a deploy spreads would keep the miss. */
export default {
  async fetch(request, env) {
    const range = request.headers.get("Range")?.match(/^bytes=(\d*)-(\d*)$/);
    const res = await env.ASSETS.fetch(request);
    const headers = new Headers(res.headers);
    headers.set("Accept-Ranges", "bytes");
    if (res.status === 404) headers.set("Cache-Control", "no-store");
    if (res.status !== 200 || request.method !== "GET" || !range || !(range[1] || range[2])) return new Response(res.body, { status: res.status, headers });
    const file = await res.arrayBuffer(), size = file.byteLength;
    const from = range[1] ? Number(range[1]) : Math.max(0, size - Number(range[2]));
    const to = range[1] && range[2] ? Math.min(Number(range[2]), size - 1) : size - 1;
    if (from > to) return new Response(null, { status: 416, headers: { "Content-Range": `bytes */${size}` } });
    headers.set("Content-Range", `bytes ${from}-${to}/${size}`);
    headers.set("Content-Length", String(to - from + 1));
    return new Response(file.slice(from, to + 1), { status: 206, headers });
  },
};
