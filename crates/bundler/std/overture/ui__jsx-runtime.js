"use strict";
const { jsx, Fragment } = require("overture:ui/runtime");
const jsxs = jsx;
module.exports = { jsx, jsxs, jsxDEV: (type, props, key) => jsx(type, props, key), Fragment };
