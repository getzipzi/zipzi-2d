// Load the locally installed Spine 4.3 TypeScript runtime (Node 24+).
import fs from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { stripTypeScriptTypes } from "node:module";

export async function loadRuntime(outputDir) {
    const runtime = path.resolve("third_party/spine-runtimes/spine-ts/spine-core/src");
    const compiled = path.join(outputDir, "spine-ts");
    fs.mkdirSync(compiled);
    fs.writeFileSync(path.join(compiled, "package.json"), '{"type":"module"}');
    for (const file of fs.readdirSync(runtime, { recursive: true }).filter(f => f.endsWith(".ts"))) {
        const output = path.join(compiled, file.replace(/\.ts$/, ".js"));
        fs.mkdirSync(path.dirname(output), { recursive: true });
        fs.writeFileSync(output, stripTypeScriptTypes(fs.readFileSync(path.join(runtime, file), "utf8"), { mode: "transform" }));
    }
    return await import(pathToFileURL(path.join(compiled, "index.js")));
}
