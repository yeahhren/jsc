# Third-party notices

Parts of Overture are derived from WebKit's JavaScriptCore, as published in Bun's fork (https://github.com/oven-sh/WebKit). Each Rust file containing derived code starts with a one-line notice naming its upstream source. That file and its upstream files are listed below with their copyright holders and licences.

Overture itself is licensed under MIT OR Apache-2.0. Code derived from LGPL-licensed upstream files appears only in build-time crates (compiler, bundler, cli, pm) and is never linked into executables that Overture produces.

## Ported files

| Overture file | Upstream file(s) | Copyright | Licence |
|---|---|---|---|
| crates/engine/src/shape.rs | Source/JavaScriptCore/runtime/Structure.cpp, Structure.h, StructureTransitionTable.h | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/exit_profile.rs | Source/JavaScriptCore/bytecode/ExitKind.h, ExitKind.cpp, DFGExitProfile.h, DFGExitProfile.cpp | Apple Inc. | BSD-2-Clause |
| crates/fast/src/ssa/reopt.rs | Source/JavaScriptCore/bytecode/CodeBlock.cpp, ExecutionCounter.cpp, dfg/DFGOSRExitCompilerCommon.cpp, dfg/DFGOperations.cpp | Apple Inc. | BSD-2-Clause |

## BSD-2-Clause

Copyright (C) Apple Inc. All rights reserved.
Copyright (C) Oven, Inc. All rights reserved.

Redistribution and use in source and binary forms, with or without modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this list of conditions and the following disclaimer.
2. Redistributions in binary form must reproduce the above copyright notice, this list of conditions and the following disclaimer in the documentation and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY APPLE INC. AND ITS CONTRIBUTORS ``AS IS'' AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE INC. OR ITS CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

## LGPL-2.0-or-later

Upstream files under the GNU Library General Public License version 2 or later are used only in build-time crates, as stated above. The full licence text is at https://www.gnu.org/licenses/old-licenses/lgpl-2.0.html.
