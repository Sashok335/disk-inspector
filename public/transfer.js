const preferences = {};
for (const name of ["theme","effects","chart","scan-load","scan-usn","favorite-paths","check-updates-on-start"]) {
  const value = localStorage.getItem("disk-inspector." + name);
  if (value !== null) preferences[name] = value;
}
document.title = "DI-PREFS:" + JSON.stringify(preferences);
