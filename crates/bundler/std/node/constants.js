"use strict";
const os = require("node:os");
const fs = require("node:fs");
module.exports = { ...os.constants.errno, ...os.constants.signals, ...fs.constants };
