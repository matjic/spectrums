// Only run with wrangler dev --remote, never deploy this upload helper.
export default {
  async fetch(request, env) {
    if (!env.UPLOAD_KEY || request.headers.get("X-Upload-Key") !== env.UPLOAD_KEY) {
      return new Response(null, {status: 403});
    }
    if (request.method === "GET") {
      const cursor = new URL(request.url).searchParams.get("cursor") || undefined;
      const result = await env.DATA.list({prefix: "v1/", cursor});
      return Response.json({items: result.objects.map(o => [o.key, o.size]), cursor: result.cursor});
    }
    if (request.method !== "POST") return new Response(null, {status:405});
    const data = await request.arrayBuffer();
    const offset = new DataView(data).getUint32(0, true) + 4;
    const entries = JSON.parse(new TextDecoder().decode(new Uint8Array(data, 4, offset - 4)));
    if (entries.length > 45) return new Response(null, {status:400});
    const httpMetadata = {contentType: "application/json", contentEncoding: "gzip",
      cacheControl: "public, max-age=31536000, immutable"};
    const pending = [...entries];
    await Promise.all(Array.from({length:6}, async () => {
      while (pending.length) {
        const [name, start, length] = pending.pop();
        if (!name.startsWith("v1/") || !name.endsWith(".json")) throw Error("Invalid key");
        await env.DATA.put(name, new Uint8Array(data, offset + start, length), {httpMetadata});
      }
    }));
    return Response.json({written: entries.length});
  }
};
