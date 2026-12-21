import { createHash } from "node:crypto";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { dirname, resolve } from "node:path";

const DEFAULT_OUTPUT = "Casks/folio.rb";
const DEFAULT_REPOSITORY = "bkeetman/folio";
const DEFAULT_PRODUCT_NAME = "Folio";
const DEFAULT_DESCRIPTION = "Calm, modern, desktop personal book library";
const DEFAULT_IDENTIFIER = "com.folio.app";

const args = process.argv.slice(2);

const takeArgValue = (flag) => {
  const index = args.indexOf(flag);
  if (index === -1) return null;
  return args[index + 1] ?? null;
};

const fetchJson = async (url, token) => {
  const response = await fetch(url, {
    headers: {
      Accept: "application/vnd.github+json",
      "User-Agent": "folio-homebrew-cask",
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
    },
  });

  if (!response.ok) {
    throw new Error(`Request failed (${response.status}) for ${url}`);
  }

  return response.json();
};

const fetchSha256 = async (url, token) => {
  const response = await fetch(url, {
    headers: {
      "User-Agent": "folio-homebrew-cask",
      ...(token ? { Authorization: `Bearer ${token}` } : {}),
    },
  });

  if (!response.ok || !response.body) {
    throw new Error(`Failed to download asset (${response.status}) from ${url}`);
  }

  const reader = response.body.getReader();
  const hash = createHash("sha256");

  while (true) {
    const { done, value } = await reader.read();
    if (done) break;
    hash.update(value);
  }

  return hash.digest("hex");
};

const readTauriConfig = async () => {
  const configPath = resolve("apps/desktop/src-tauri/tauri.conf.json");
  const raw = await readFile(configPath, "utf8");
  return JSON.parse(raw);
};

const resolveVersion = async (tauriConfig) => {
  const explicitVersion =
    takeArgValue("--version") ??
    process.env.HOMEBREW_CASK_VERSION ??
    process.env.GITHUB_REF_NAME?.replace(/^v/, "");

  return explicitVersion || tauriConfig.version;
};

const findAssetByNames = (assets, names) => {
  const asset = assets.find((entry) => names.includes(entry.name));
  if (!asset) {
    throw new Error(`Missing release asset. Tried: ${names.join(", ")}`);
  }
  return asset;
};

const buildCask = ({
  version,
  repository,
  homepage,
  productName,
  description,
  identifier,
  armSha256,
  intelSha256,
}) => `cask "folio" do
  arch arm: "aarch64", intel: "x64"

  version "${version}"
  sha256 arm:   "${armSha256}",
         intel: "${intelSha256}"

  url "https://github.com/${repository}/releases/download/v#{version}/${productName}_#{version}_#{arch}.dmg",
      verified: "github.com/${repository}/"
  name "${productName}"
  desc "${description}"
  homepage "${homepage}"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "${productName}.app"

  zap trash: [
    "~/Library/Application Support/${identifier}",
    "~/Library/Caches/${identifier}",
    "~/Library/Logs/${identifier}",
    "~/Library/Preferences/${identifier}.plist",
    "~/Library/Saved Application State/${identifier}.savedState",
  ]

  caveats <<~EOS
    ${productName} is currently distributed without Apple notarization.

    If macOS blocks the app after install, run:
      xattr -cr /Applications/${productName}.app
  EOS
end
`;

const main = async () => {
  const tauriConfig = await readTauriConfig();
  const version = await resolveVersion(tauriConfig);
  const repository = takeArgValue("--repo") ?? process.env.GITHUB_REPOSITORY ?? DEFAULT_REPOSITORY;
  const outputPath = resolve(takeArgValue("--output") ?? process.env.HOMEBREW_CASK_OUTPUT ?? DEFAULT_OUTPUT);
  const token = takeArgValue("--token") ?? process.env.GITHUB_TOKEN ?? null;
  const homepage = `https://github.com/${repository}`;
  const productName = tauriConfig.productName || DEFAULT_PRODUCT_NAME;
  const description = DEFAULT_DESCRIPTION;
  const identifier = tauriConfig.identifier || DEFAULT_IDENTIFIER;

  const release = await fetchJson(
    `https://api.github.com/repos/${repository}/releases/tags/v${version}`,
    token
  );
  const assets = release.assets || [];

  const armAsset = findAssetByNames(assets, [`${productName}_${version}_aarch64.dmg`]);
  const intelAsset = findAssetByNames(assets, [
    `${productName}_${version}_x64.dmg`,
    `${productName}_${version}_x86_64.dmg`,
  ]);

  const [armSha256, intelSha256] = await Promise.all([
    fetchSha256(armAsset.browser_download_url, token),
    fetchSha256(intelAsset.browser_download_url, token),
  ]);

  const cask = buildCask({
    version,
    repository,
    homepage,
    productName,
    description,
    identifier,
    armSha256,
    intelSha256,
  });

  await mkdir(dirname(outputPath), { recursive: true });
  await writeFile(outputPath, cask);
  console.log(`Wrote ${outputPath}`);
};

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
