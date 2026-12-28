// Only run with wrangler dev --remote, never deploy this upload helper.
export default {
  async fetch(request, env) {
    if (!env.UPLOAD_KEY || request.headers.get("X-Upload-Key") !== env.UPLOAD_KEY) {
      return new Response(null, {status: 403});
    }
    const prefix = env.UPLOAD_PREFIX ?? "v1/";
    if (!/^(?:v1|update-[a-z0-9-]+)\/$/.test(prefix)) {
      return new Response(null, {status: 400});
    }
    const incremental = prefix !== "v1/";
    if (request.method === "GET") {
      const cursor = new URL(request.url).searchParams.get("cursor") || undefined;
      const result = await env.DATA.list({prefix, cursor, include: incremental ? ["customMetadata"] : []});
      const items = result.objects.map(object => [
        object.key, incremental ? [object.size, object.customMetadata?.sha256 ?? null] : object.size,
      ]);
      return Response.json({items, cursor: result.cursor, prefix});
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
        const [name, start, length, sha256] = pending.pop();
        if (!name.startsWith(prefix) || !name.endsWith(".json")) throw Error("Invalid key");
        const options = {httpMetadata};
        if (incremental) {
          if (!/^[a-f0-9]{64}$/.test(sha256)) throw Error("Invalid checksum");
          options.onlyIf = new Headers({"If-None-Match": "*"});
          options.sha256 = sha256;
          options.customMetadata = {sha256};
        }
        const stored = await env.DATA.put(name, new Uint8Array(data, offset + start, length), options);
        if (incremental && !stored) {
          const existing = await env.DATA.head(name);
          if (existing?.size !== length || existing.customMetadata?.sha256 !== sha256) {
            throw Error("Existing object differs from " + name);
          }
        }
      }
    }));
    return Response.json({written: entries.length});
  }
};
