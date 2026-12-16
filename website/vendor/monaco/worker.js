/* Monaco worker bootstrap. The bundled editor worker loads its own AMD
   modules from this directory, which contains the `vs/` tree. */
self.MonacoEnvironment = {
  baseUrl: new URL('./', self.location.href).href,
};
importScripts(self.MonacoEnvironment.baseUrl + 'vs/base/worker/workerMain.js');
