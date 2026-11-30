// The host has already matched this module to the selected dialect or project default.
let excluded = [];
try {
  if (await host.exists("dbt_project.yml") && await host.exists("target/manifest.json")) {
    excluded = ["target/compiled", "target/run"];
  }
} catch {
  // Document-only grants still permit offline completion.
}
return {
  active: true,
  startLanguageServer: typeof host.context.projectSqlDialect === "string",
  excludeDirs: excluded,
};
