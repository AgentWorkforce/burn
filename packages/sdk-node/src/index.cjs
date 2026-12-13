'use strict';

const createFacade = require('./facade.cjs');
module.exports = createFacade(require('./binding.cjs'));
