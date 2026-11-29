/// <reference types="everyinit/vite" />

interface ImportMetaEnv {
  readonly PUBLIC_DOCS_CHANNEL?: "canary" | "preview";
  readonly PUBLIC_DOCS_CANARY_VERSION?: string;
}
