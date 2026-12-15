cmake_minimum_required(VERSION 3.20)
project(tsbe_render VERSION 0.1.0 LANGUAGES CXX)

# The renderer is header-heavy by design: math, mesh and scene are inline, and
# only the rasteriser needs a translation unit. That keeps the API usable from
# the wasm bridge, which cannot link a library built here.
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_EXTENSIONS OFF)

if(NOT CMAKE_BUILD_TYPE)
  set(CMAKE_BUILD_TYPE Release)
endif()

add_library(tsbe_render STATIC
  src/framebuffer.cpp
  src/sprite.cpp
  src/gpu.cpp
)
target_include_directories(tsbe_render PUBLIC ${CMAKE_CURRENT_SOURCE_DIR}/include)
target_compile_options(tsbe_render PRIVATE -Wall -Wextra -Wpedantic -Wshadow -Wconversion)
target_link_libraries(tsbe_render PUBLIC ${CMAKE_DL_LIBS})

add_executable(tsbe_render_tests tests/render_tests.cpp)
target_link_libraries(tsbe_render_tests PRIVATE tsbe_render)

add_executable(tsbe_render_thumbnail tools/thumbnail.cpp)
target_link_libraries(tsbe_render_thumbnail PRIVATE tsbe_render)

enable_testing()
add_test(NAME render_tests COMMAND tsbe_render_tests)
