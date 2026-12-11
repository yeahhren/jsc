import { copyFileSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const site = join(dirname(fileURLToPath(import.meta.url)), "..");
const src = join(site, "..", "scripts", "installers");
const pub = join(site, "public");
mkdirSync(pub, { recursive: true });
copyFileSync(join(src, "install.sh"), join(pub, "install"));
copyFileSync(join(src, "install.sh"), join(pub, "install.sh"));
copyFileSync(join(src, "install.ps1"), join(pub, "install.ps1"));
writeFileSync(join(pub, "CNAME"), "overturelang.com\n");
writeFileSync(join(pub, ".nojekyll"), "");
