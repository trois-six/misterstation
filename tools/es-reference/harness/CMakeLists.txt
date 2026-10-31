# Differential-test harness: EmulationStation's own es-core and es-app
# sources (every .cpp except main.cpp) linked into a line-protocol server
# (harness.cpp). The OpenGL backend is replaced by renderer_stub.cpp so the
# harness runs without a display: no USE_OPENGL_* define is set, which
# compiles every Renderer_*.cpp to nothing, and the stub provides the
# backend functions (textures get fake ids, drawing does nothing).
#
#   cmake -S tools/es-reference/harness -B <build> -DES_SOURCE_DIR=<es checkout>
#
# Configured by scripts/build-es-reference.sh.
cmake_minimum_required(VERSION 3.10)
project(es-harness CXX C)

if(NOT ES_SOURCE_DIR)
  message(FATAL_ERROR "ES_SOURCE_DIR must point to the EmulationStation checkout")
endif()

list(APPEND CMAKE_MODULE_PATH
  ${ES_SOURCE_DIR}/CMake/Utils
  ${ES_SOURCE_DIR}/CMake/Packages)

# Same dependencies as ES's top-level CMakeLists.txt (minus OpenGL).
find_package(Freetype REQUIRED)
find_package(FreeImage REQUIRED)
find_package(SDL2 REQUIRED)
find_package(CURL REQUIRED)
find_package(VLC REQUIRED)
find_package(RapidJSON REQUIRED)
find_package(ALSA REQUIRED)

# ES's flags (GCC branch of its CMakeLists.txt).
set(CMAKE_CXX_FLAGS "${CMAKE_CXX_FLAGS} -std=c++11 -Wno-attributes -O2")

# ES's bundled libraries, built as in ES (external/CMakeLists.txt with the
# pugixml submodule).
add_subdirectory(${ES_SOURCE_DIR}/external/nanosvg nanosvg)
add_subdirectory(${ES_SOURCE_DIR}/external/pugixml pugixml EXCLUDE_FROM_ALL)

include_directories(
  ${FREETYPE_INCLUDE_DIRS}
  ${FreeImage_INCLUDE_DIRS}
  ${SDL2_INCLUDE_DIRS}
  ${CURL_INCLUDE_DIR}
  ${VLC_INCLUDE_DIR}
  ${RAPIDJSON_INCLUDE_DIRS}
  ${ALSA_INCLUDE_DIRS}
  ${ES_SOURCE_DIR}/external
  ${ES_SOURCE_DIR}/es-core/src
  ${ES_SOURCE_DIR}/es-app/src)

file(GLOB_RECURSE ES_CORE_SOURCES ${ES_SOURCE_DIR}/es-core/src/*.cpp)
file(GLOB_RECURSE ES_APP_SOURCES ${ES_SOURCE_DIR}/es-app/src/*.cpp)
list(REMOVE_ITEM ES_APP_SOURCES ${ES_SOURCE_DIR}/es-app/src/main.cpp)

add_library(es-sources STATIC ${ES_CORE_SOURCES} ${ES_APP_SOURCES})
target_link_libraries(es-sources pugixml nanosvg)

add_executable(es-harness harness.cpp renderer_stub.cpp)
target_include_directories(es-harness PRIVATE ${ES_SOURCE_DIR}/external/pugixml/src)
# es-core and es-app reference each other (Window -> views, ...): link the
# archive as a whole.
target_link_libraries(es-harness
  -Wl,--whole-archive es-sources -Wl,--no-whole-archive
  ${FREETYPE_LIBRARIES}
  ${FreeImage_LIBRARIES}
  ${SDL2_LIBRARIES}
  ${CURL_LIBRARIES}
  ${VLC_LIBRARIES}
  ${ALSA_LIBRARY}
  pugixml
  nanosvg
  pthread)
