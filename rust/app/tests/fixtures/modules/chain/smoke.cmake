# `cmake -P` smoke test: include the generated file and check that it is valid
# CMake and that every module build.cmake ran in dependency order.
include("${HX_MODULES_FILE}")

if(NOT HX_MODULE_ORDER STREQUAL "c;b;a")
  message(FATAL_ERROR "unexpected HX_MODULE_ORDER: '${HX_MODULE_ORDER}'")
endif()
if(NOT HX_SMOKE_ORDER STREQUAL "c;b;a")
  message(FATAL_ERROR "unexpected include order: '${HX_SMOKE_ORDER}'")
endif()
message(STATUS "hx_modules.cmake ok: ${HX_SMOKE_ORDER}")
