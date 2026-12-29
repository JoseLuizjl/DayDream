import hooks from "eslint-plugin-react-hooks";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: [".*/", "dist", "target", "src-tauri", "node_modules", "tools", "crates"] },
  ...tseslint.configs.recommended,
  { files: ["src/**/*.{ts,tsx}"], ...hooks.configs.flat.recommended },
);
